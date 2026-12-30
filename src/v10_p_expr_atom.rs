//! Expression atom/head parsing for v1.0 profiles.

use crate::v10::ast::*;
use crate::v10::lex::TokKind;
use crate::v10::parse::Parser;

pub(super) fn is_number_atom(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    let mut parts = t.split('.');
    let a = parts.next().unwrap_or("");
    if a.is_empty() || !a.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match parts.next() {
        None => parts.next().is_none(),
        Some(b) => !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) && parts.next().is_none(),
    }
}

impl<'a> Parser<'a> {
    pub(crate) fn parse_expr(&mut self) -> VExpr {
        let Some(tok) = self.peek() else {
            self.err(
                "E_SYNTAX",
                "expression",
                1,
                1,
                "Missing expression",
                "Add a literal, identifier, or form.",
            );
            return self.dummy(1, 1, "missing");
        };
        let (line, col) = (tok.line, tok.col);
        match &tok.kind {
            TokKind::Str(s) => {
                let v = VExpr::new(
                    VExprKind::Lit(VLit::Str(s.clone())),
                    line,
                    col,
                    "\"...\"".into(),
                );
                self.bump();
                v
            }
            TokKind::Bytes(b) => {
                let v = VExpr::new(
                    VExprKind::Lit(VLit::Bytes(b.clone())),
                    line,
                    col,
                    "b\"...\"".into(),
                );
                self.bump();
                v
            }
            TokKind::Atom(s) => {
                let s = s.clone();
                self.bump();
                if s == "true" || s == "false" {
                    return VExpr::new(VExprKind::Lit(VLit::Bool(s == "true")), line, col, s);
                }
                if is_number_atom(&s) {
                    return VExpr::new(VExprKind::Lit(VLit::Number(s.clone())), line, col, s);
                }
                if s.bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return VExpr::new(VExprKind::Ident(s.clone()), line, col, s);
                }
                self.err(
                    "E_SYNTAX",
                    &s,
                    line,
                    col,
                    format!("Unexpected atom '{}' in expression", s),
                    "Use a literal, identifier, or list form.",
                );
                self.dummy(line, col, &s)
            }
            TokKind::LParen => {
                self.bump();
                self.depth += 1;
                if self.depth > 128 {
                    self.err(
                        "E_DEPTH",
                        "(",
                        line,
                        col,
                        "S-expression nesting depth exceeds 128",
                        "Reduce nesting depth.",
                    );
                    self.skip_to_close();
                    self.bump();
                    self.depth -= 1;
                    return self.dummy(line, col, "depth");
                }
                let expr = self.parse_list(line, col);
                self.depth -= 1;
                expr
            }
            TokKind::RParen => {
                self.bump();
                self.err(
                    "E_SYNTAX",
                    ")",
                    line,
                    col,
                    "Unexpected ')' in expression position",
                    "Remove the extra ')' or add an expression.",
                );
                self.dummy(line, col, ")")
            }
        }
    }
}
