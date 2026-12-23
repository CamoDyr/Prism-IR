//! Parser for intra-module (call fn arg...) expressions.

use super::parser_cursor::Cursor;
use super::parser_expr::parse_expr_required;
use crate::ast::{CallExpr, ExprKind};
use crate::diagnostics::Diagnostic;
use crate::lexer::TokenKind;

pub(super) fn parse_call(cur: &mut Cursor<'_>) -> Result<ExprKind, Diagnostic> {
    let name_tok = cur.peek().ok_or_else(|| {
        Diagnostic::new(
            "E_PAREN",
            "call",
            1,
            1,
            "Unexpected end of input after 'call'",
            "Use (call fn_name arg1 arg2 ...).",
        )
    })?;
    let name = match &name_tok.kind {
        TokenKind::Ident(n) => n.clone(),
        _ => {
            return Err(Diagnostic::new(
                "E_SYNTAX",
                &name_tok.canon,
                name_tok.line,
                name_tok.col,
                format!(
                    "Expected function name after 'call', found '{}'",
                    name_tok.canon
                ),
                "Use (call fn_name arg1 arg2 ...); functions are defined in the same module.",
            ))
        }
    };
    cur.pos += 1;
    let mut args = Vec::new();
    while !cur.at_rparen() {
        if cur.peek().is_none() {
            return Err(cur.syntax_here(
                "Unclosed (call ...) form",
                "Add the missing ')' after the call arguments.",
            ));
        }
        args.push(parse_expr_required(cur, "call argument")?);
    }
    Ok(ExprKind::Call(CallExpr { name, args }))
}
