//! Let-binding parsing for Prism-IR expressions.

use super::parser_expr::{parse_expr_required, Cursor};
use crate::ast::{Binding, Type};
use crate::diagnostics::Diagnostic;
use crate::lexer::TokenKind;
use crate::literals::truncate_node;

pub(super) fn parse_let_bindings(
    cur: &mut Cursor<'_>,
    let_line: usize,
    let_col: usize,
) -> Result<Vec<Binding>, Diagnostic> {
    let head = match cur.peek() {
        Some(t) => t,
        None => {
            return Err(cur.syntax_here(
                "Expected '(' after let",
                "Use (let ((x u32 expr) ...) body).",
            ))
        }
    };
    if !matches!(head.kind, TokenKind::LParen) {
        return Err(cur.syntax_at(
            head,
            "Expected '(' to start let bindings",
            "Use (let ((x u32 expr) ...) body); an empty list (let () body) is allowed.",
        ));
    }
    cur.pos += 1;
    let mut bindings = Vec::new();
    loop {
        match cur.peek() {
            Some(t) if matches!(t.kind, TokenKind::RParen) => {
                cur.pos += 1;
                break;
            }
            Some(t) if matches!(t.kind, TokenKind::LParen) => {
                cur.pos += 1;
            }
            Some(t) => {
                return Err(cur.syntax_at(
                    t,
                    format!("Malformed let binding list: unexpected token '{}'", t.canon),
                    "Each binding is (name type expr), e.g. ((x u32 (+ a b))).",
                ))
            }
            None => {
                return Err(Diagnostic::new(
                    "E_PAREN",
                    "let",
                    let_line,
                    let_col,
                    "Unclosed let binding list",
                    "Close the binding list and let form with ')'.",
                ))
            }
        }
        let name_tok = match cur.peek() {
            Some(t) => t.clone(),
            None => return Err(cur.syntax_here("Expected binding name", "Use (name type expr).")),
        };
        let name = match &name_tok.kind {
            TokenKind::Ident(n) => n.clone(),
            _ => {
                return Err(Diagnostic::new(
                    "E_SYNTAX",
                    &truncate_node(&name_tok.canon),
                    name_tok.line,
                    name_tok.col,
                    "Expected let binding name identifier",
                    "Binding names match [A-Za-z_][A-Za-z0-9_]*.",
                ))
            }
        };
        cur.pos += 1;
        let ty_tok = match cur.peek() {
            Some(t) => t.clone(),
            None => {
                return Err(cur.syntax_here(
                    "Expected binding type",
                    "Use one of u32, i64, f64, bool, str.",
                ))
            }
        };
        let ty = match &ty_tok.kind {
            TokenKind::Keyword(k) => Type::from_keyword(k),
            _ => None,
        };
        let ty = match ty {
            Some(t) => t,
            None => {
                return Err(Diagnostic::new(
                    "E_SYNTAX",
                    &truncate_node(&ty_tok.canon),
                    ty_tok.line,
                    ty_tok.col,
                    "Expected a type name in let binding",
                    "Use one of u32, i64, f64, bool, str.",
                ))
            }
        };
        cur.pos += 1;
        let init = parse_expr_required(cur, "let initializer")?;
        match cur.peek() {
            Some(t) if matches!(t.kind, TokenKind::RParen) => cur.pos += 1,
            Some(t) => {
                return Err(cur.syntax_at(
                    t,
                    "Let binding must be (name type expr)",
                    "Close each let binding with ')' after its initializer expression.",
                ))
            }
            None => {
                return Err(Diagnostic::new(
                    "E_PAREN",
                    "let",
                    let_line,
                    let_col,
                    "Unclosed let binding",
                    "Close each binding and the binding list with ')'.",
                ))
            }
        }
        bindings.push(Binding {
            name,
            ty,
            init,
            line: name_tok.line,
            col: name_tok.col,
            node: name_tok.canon.clone(),
        });
    }
    Ok(bindings)
}
