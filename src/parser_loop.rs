//! Parser for bounded accumulator loops:
//! (loop_bounded ((i u32) start end) ((acc i64) init) (max_steps N) step)

use super::parser_cursor::Cursor;
use super::parser_expr::parse_expr_required;
use crate::ast::{ExprKind, LoopExpr, Type};
use crate::diagnostics::Diagnostic;
use crate::lexer::TokenKind;

fn expect_lparen(cur: &mut Cursor<'_>, what: &str, hint: &str) -> Result<(), Diagnostic> {
    match cur.peek() {
        Some(t) if matches!(t.kind, TokenKind::LParen) => {
            cur.pos += 1;
            Ok(())
        }
        Some(t) => Err(cur.syntax_at(t, format!("Expected '(' for {}", what), hint)),
        None => Err(cur.syntax_here(format!("Expected '(' for {}", what), hint)),
    }
}

fn expect_ident(cur: &mut Cursor<'_>, what: &str) -> Result<String, Diagnostic> {
    let tok = cur.peek().ok_or_else(|| {
        cur.syntax_here(
            format!("Expected identifier for {}", what),
            "Loop variables use [A-Za-z_][A-Za-z0-9_]*.",
        )
    })?;
    match &tok.kind {
        TokenKind::Ident(n) => {
            let name = n.clone();
            cur.pos += 1;
            Ok(name)
        }
        _ => Err(cur.syntax_at(
            tok,
            format!("Expected identifier for {}", what),
            "Loop variables use [A-Za-z_][A-Za-z0-9_]*.",
        )),
    }
}

fn parse_type(cur: &mut Cursor<'_>, what: &str) -> Result<Type, Diagnostic> {
    let tok = cur.peek().ok_or_else(|| {
        cur.syntax_here(
            format!("Expected type for {}", what),
            "Use one of u32, i64, f64, bool, str.",
        )
    })?;
    let ty = match &tok.kind {
        TokenKind::Keyword(k) => Type::from_keyword(k),
        _ => None,
    };
    let ty = ty.ok_or_else(|| {
        Diagnostic::new(
            "E_SYNTAX",
            &tok.canon,
            tok.line,
            tok.col,
            format!("Expected type name for {}, found '{}'", what, tok.canon),
            "Use one of u32, i64, f64, bool, str.",
        )
    })?;
    cur.pos += 1;
    Ok(ty)
}

fn parse_max_steps(cur: &mut Cursor<'_>) -> Result<(u32, String, usize, usize), Diagnostic> {
    expect_lparen(
        cur,
        "max_steps clause",
        "Use (max_steps N) with an integer literal 1 <= N <= 100000.",
    )?;
    let kw = cur
        .peek()
        .ok_or_else(|| cur.syntax_here("Expected max_steps keyword", "Use (max_steps N)."))?;
    let ok = matches!(&kw.kind, TokenKind::Keyword(k) if k == "max_steps");
    if !ok {
        return Err(cur.syntax_at(
            kw,
            "Expected max_steps clause",
            "The loop bound clause must be (max_steps N).",
        ));
    }
    cur.pos += 1;
    let ntok = cur.peek().ok_or_else(|| {
        cur.syntax_here(
            "Missing max_steps integer literal",
            "Use (max_steps N), where N is an integer literal 1..=100000.",
        )
    })?;
    let parsed = match &ntok.kind {
        TokenKind::Number(raw) if !raw.contains('.') => {
            if raw.len() > 1 && raw.starts_with('0') {
                None
            } else {
                raw.parse::<i64>().ok()
            }
        }
        _ => None,
    };
    let n = match parsed {
        Some(v) if (1..=100_000).contains(&v) => v as u32,
        _ => return Err(Diagnostic::new(
            "E_LOOP_BOUND",
            &ntok.canon,
            ntok.line,
            ntok.col,
            "max_steps must be an integer literal between 1 and 100000",
            "Use (max_steps N), where N is an integer literal 1..=100000 without leading zeros.",
        )),
    };
    let node = ntok.canon.clone();
    let line = ntok.line;
    let col = ntok.col;
    cur.pos += 1;
    cur.expect_rparen("max_steps clause")?;
    Ok((n, node, line, col))
}

pub(super) fn parse_loop(cur: &mut Cursor<'_>) -> Result<ExprKind, Diagnostic> {
    expect_lparen(
        cur,
        "loop_bounded index clause",
        "Use (loop_bounded ((i u32) start end) ((acc i64) init) (max_steps N) step).",
    )?;
    expect_lparen(cur, "loop index variable", "Expected ((i u32) start end).")?;
    let index = expect_ident(cur, "loop index")?;
    let index_ty = parse_type(cur, "loop index")?;
    cur.expect_rparen("loop index variable")?;
    let start = parse_expr_required(cur, "loop start")?;
    let end = parse_expr_required(cur, "loop end")?;
    cur.expect_rparen("loop_bounded index clause")?;

    expect_lparen(
        cur,
        "loop_bounded accumulator clause",
        "Use ((acc i64) init_expr).",
    )?;
    expect_lparen(
        cur,
        "loop accumulator variable",
        "Expected ((acc i64) init).",
    )?;
    let acc = expect_ident(cur, "loop accumulator")?;
    let acc_ty = parse_type(cur, "loop accumulator")?;
    cur.expect_rparen("loop accumulator variable")?;
    let init = parse_expr_required(cur, "loop accumulator initializer")?;
    cur.expect_rparen("loop_bounded accumulator clause")?;

    let (max_steps, max_node, max_line, max_col) = parse_max_steps(cur)?;
    let step = parse_expr_required(cur, "loop_bounded step expression")?;
    Ok(ExprKind::Loop(LoopExpr {
        index,
        index_ty,
        start: Box::new(start),
        end: Box::new(end),
        acc,
        acc_ty,
        init: Box::new(init),
        max_steps,
        max_node,
        max_line,
        max_col,
        step: Box::new(step),
    }))
}
