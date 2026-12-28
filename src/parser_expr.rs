//! Expression parsing for Prism-IR.

pub(crate) use super::parser_cursor::Cursor;
use super::parser_io::parse_io_kind;
use super::parser_let::parse_let_bindings;
use super::{matching_close, render_range};
use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::truncate_node;

pub(super) fn parse_literal_tok(tok: &Token) -> Option<Literal> {
    match &tok.kind {
        TokenKind::Number(raw) => Some(Literal {
            kind: LitKind::Number(raw.clone()),
            text: tok.canon.clone(),
            line: tok.line,
            col: tok.col,
        }),
        TokenKind::Str(s) => Some(Literal {
            kind: LitKind::Str(s.clone()),
            text: tok.canon.clone(),
            line: tok.line,
            col: tok.col,
        }),
        TokenKind::Keyword(k) if k == "true" || k == "false" => Some(Literal {
            kind: LitKind::Bool(k == "true"),
            text: tok.canon.clone(),
            line: tok.line,
            col: tok.col,
        }),
        _ => None,
    }
}

pub(super) fn parse_expr(cur: &mut Cursor<'_>) -> Result<Expr, Diagnostic> {
    let start = cur.pos;
    let tok = match cur.peek() {
        Some(t) => t,
        None => {
            return Err(cur.syntax_here(
                "Expected an expression",
                "Add a literal, identifier, or expression form.",
            ))
        }
    };
    let line = tok.line;
    let col = tok.col;
    let kind = match &tok.kind {
        TokenKind::Number(raw) => {
            let raw = raw.clone();
            let text = tok.canon.clone();
            cur.pos += 1;
            ExprKind::Lit(Literal {
                kind: LitKind::Number(raw),
                text,
                line,
                col,
            })
        }
        TokenKind::Str(s) => {
            let s = s.clone();
            let text = tok.canon.clone();
            cur.pos += 1;
            ExprKind::Lit(Literal {
                kind: LitKind::Str(s),
                text,
                line,
                col,
            })
        }
        TokenKind::Keyword(k) if k == "true" || k == "false" => {
            let b = k == "true";
            let text = tok.canon.clone();
            cur.pos += 1;
            ExprKind::Lit(Literal {
                kind: LitKind::Bool(b),
                text,
                line,
                col,
            })
        }
        TokenKind::Ident(name) => {
            let name = name.clone();
            cur.pos += 1;
            ExprKind::Ident(name)
        }
        TokenKind::LParen => {
            let lparen = cur.pos;
            let close = matching_close(cur.toks, lparen);
            let node_src = truncate_node(&render_range(cur.toks, lparen + 1, close));
            cur.pos += 1;
            let head = match cur.peek() {
                Some(h) => h,
                None => {
                    return Err(cur.syntax_here(
                        "Expected expression after '('",
                        "Add an expression or remove the '('.",
                    ))
                }
            };
            if matches!(head.kind, TokenKind::RParen) {
                return Err(Diagnostic::new(
                    "E_SYNTAX",
                    "()",
                    line,
                    col,
                    "Empty expression list '()'",
                    "A list expression must start with a known form such as let, if, ret, or an operator.",
                ));
            }
            let unknown = |head_canon: String| {
                let hint = if head_canon == "to_f64" || head_canon == "to-f64" {
                    "(to-f64 x) is a built-in form, not a library function; write it directly without (use ...) or (call ...)."
                } else {
                    "Allowed forms: literal, identifier, let, if, ret, and, or, not, + - * /, comparisons, ==, !=, to-f64, read-file, write-file, append-file, file-exists, call, loop_bounded."
                };
                Diagnostic::new(
                    "E_UNKNOWN_FORM",
                    &node_src,
                    line,
                    col,
                    format!("Unknown expression form '{}'", head_canon),
                    hint,
                )
            };
            let build = |cur: &mut Cursor<'_>, kind: ExprKind, line: usize, col: usize| {
                cur.expect_rparen("expression")?;
                let end = cur.pos;
                Ok(Expr {
                    kind,
                    line,
                    col,
                    canon: render_range(cur.toks, start, end),
                    ty: None,
                })
            };
            let result = match &head.kind {
                TokenKind::Keyword(k) => {
                    let k = k.clone();
                    let head_canon = head.canon.clone();
                    cur.pos += 1;
                    match k.as_str() {
                        "let" => {
                            let bindings = parse_let_bindings(cur, line, col)?;
                            let body = parse_expr_required(cur, "let body")?;
                            build(cur, ExprKind::Let(bindings, Box::new(body)), line, col)
                        }
                        "if" => {
                            let c = parse_expr_required(cur, "if condition")?;
                            let t = parse_expr_required(cur, "if then-branch")?;
                            let e = parse_expr_required(cur, "if else-branch")?;
                            build(
                                cur,
                                ExprKind::If(Box::new(c), Box::new(t), Box::new(e)),
                                line,
                                col,
                            )
                        }
                        "ret" => {
                            let e = parse_expr_required(cur, "ret")?;
                            build(cur, ExprKind::Ret(Box::new(e)), line, col)
                        }
                        "not" => {
                            let e = parse_expr_required(cur, "not")?;
                            build(cur, ExprKind::Not(Box::new(e)), line, col)
                        }
                        "to-f64" => {
                            let e = parse_expr_required(cur, "to-f64")?;
                            build(cur, ExprKind::ToF64(Box::new(e)), line, col)
                        }
                        "read-file" | "write-file" | "append-file" | "file-exists" => {
                            let kind = parse_io_kind(&k, cur).expect("io keyword")?;
                            build(cur, kind, line, col)
                        }
                        "call" => {
                            let kind = super::parser_call::parse_call(cur)?;
                            build(cur, kind, line, col)
                        }
                        "loop_bounded" => {
                            let kind = super::parser_loop::parse_loop(cur)?;
                            build(cur, kind, line, col)
                        }
                        "and" | "or" => {
                            let op = if k == "and" { BinOp::And } else { BinOp::Or };
                            let a = parse_expr_required(cur, &k)?;
                            let b = parse_expr_required(cur, &k)?;
                            build(
                                cur,
                                ExprKind::Binary(op, Box::new(a), Box::new(b)),
                                line,
                                col,
                            )
                        }
                        _ => Err(unknown(head_canon)),
                    }
                }
                TokenKind::Op(op) => {
                    let op = op.clone();
                    let head_canon = head.canon.clone();
                    cur.pos += 1;
                    let bin = match op.as_str() {
                        "+" | "-" | "*" | "/" | "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                            BinOp::from_symbol(&op).expect("operator classified")
                        }
                        _ => return Err(unknown(head_canon)),
                    };
                    let a = parse_expr_required(cur, &op)?;
                    let b = parse_expr_required(cur, &op)?;
                    build(
                        cur,
                        ExprKind::Binary(bin, Box::new(a), Box::new(b)),
                        line,
                        col,
                    )
                }
                _ => Err(unknown(head.canon.clone())),
            };
            return result;
        }
        _ => {
            return Err(cur.syntax_at(
                tok,
                format!("Unexpected token '{}' in expression", tok.canon),
                "Expected a literal, identifier, or a parenthesized expression form.",
            ))
        }
    };
    let end = cur.pos;
    Ok(Expr {
        kind,
        line,
        col,
        canon: render_range(cur.toks, start, end),
        ty: None,
    })
}

pub(super) fn parse_expr_required(cur: &mut Cursor<'_>, what: &str) -> Result<Expr, Diagnostic> {
    if cur.at_rparen() {
        return Err(cur.syntax_here(
            format!("Missing {} expression", what),
            "Add the required operand before ')'.",
        ));
    }
    parse_expr(cur)
}
