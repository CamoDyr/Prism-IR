//! Example clause parsing for Prism-IR.

use super::parser_expr::{parse_literal_tok, Cursor};
use crate::ast::Example;
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};

pub(super) fn parse_example(
    cur: &mut Cursor<'_>,
    open: &Token,
    node: &str,
) -> Result<Example, Diagnostic> {
    let bad = |cur: &Cursor<'_>, msg: &str| {
        let _ = cur;
        Diagnostic::new(
            "E_EXAMPLE",
            node,
            open.line,
            open.col,
            msg,
            "Use (example (p1 lit1) (p2 lit2) ... => litResult) with every parameter in declaration order.",
        )
    };
    let mut args = Vec::new();
    while let Some(t) = cur.peek() {
        if !matches!(t.kind, TokenKind::LParen) {
            break;
        }
        cur.pos += 1;
        let name_tok = match cur.peek() {
            Some(t) => t.clone(),
            None => return Err(bad(cur, "Malformed example argument")),
        };
        let name = match &name_tok.kind {
            TokenKind::Ident(n) => n.clone(),
            _ => {
                return Err(bad(
                    cur,
                    "Expected parameter identifier in example argument",
                ))
            }
        };
        cur.pos += 1;
        let lit_tok = match cur.peek() {
            Some(t) => t.clone(),
            None => return Err(bad(cur, "Missing example argument literal")),
        };
        let lit = match parse_literal_tok(&lit_tok) {
            Some(l) => l,
            None => return Err(bad(cur, "Example argument must be a literal")),
        };
        cur.pos += 1;
        match cur.peek() {
            Some(t) if matches!(t.kind, TokenKind::RParen) => cur.pos += 1,
            _ => return Err(bad(cur, "Malformed example argument: expected ')'")),
        }
        args.push((name, lit));
    }
    let arrow = match cur.peek() {
        Some(t) => t.clone(),
        None => return Err(bad(cur, "Missing '=>' in example")),
    };
    if !matches!(&arrow.kind, TokenKind::Op(o) if o == "=>") {
        return Err(bad(cur, "Expected '=>' after example arguments"));
    }
    cur.pos += 1;
    let exp_tok = match cur.peek() {
        Some(t) => t.clone(),
        None => return Err(bad(cur, "Missing expected literal in example")),
    };
    let expected = match parse_literal_tok(&exp_tok) {
        Some(l) => l,
        None => return Err(bad(cur, "Expected example result must be a literal")),
    };
    cur.pos += 1;
    match cur.peek() {
        Some(t) if matches!(t.kind, TokenKind::RParen) => cur.pos += 1,
        _ => {
            return Err(bad(
                cur,
                "Malformed example: expected ')' after result literal",
            ))
        }
    }
    Ok(Example {
        args,
        expected,
        line: open.line,
        col: open.col,
        node: node.to_string(),
    })
}
