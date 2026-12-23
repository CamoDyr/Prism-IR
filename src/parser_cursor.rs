//! Parser cursor and syntax helpers shared by expression-form parsers.

use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::truncate_node;

pub(crate) struct Cursor<'a> {
    pub(crate) toks: &'a [Token],
    pub(crate) pos: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn peek(&self) -> Option<&'a Token> {
        self.toks.get(self.pos)
    }

    pub(crate) fn at_rparen(&self) -> bool {
        matches!(self.peek().map(|t| &t.kind), Some(TokenKind::RParen))
    }

    pub(crate) fn syntax_at(&self, tok: &Token, msg: impl Into<String>, hint: &str) -> Diagnostic {
        Diagnostic::new(
            "E_SYNTAX",
            &truncate_node(&tok.canon),
            tok.line,
            tok.col,
            msg,
            hint,
        )
    }

    pub(crate) fn expect_rparen(&mut self, what: &str) -> Result<(), Diagnostic> {
        match self.peek() {
            Some(tok) if matches!(tok.kind, TokenKind::RParen) => {
                self.pos += 1;
                Ok(())
            }
            Some(tok) => Err(self.syntax_at(
                tok,
                format!("Malformed {}: unexpected token '{}'", what, tok.canon),
                &format!(
                    "Check the number of operands and close the {} form with ')'.",
                    what
                ),
            )),
            None => Err(Diagnostic::new(
                "E_PAREN",
                ")",
                1,
                1,
                format!("Unexpected end of input while parsing {}", what),
                "Add the missing ')'.",
            )),
        }
    }

    pub(crate) fn syntax_here(&self, msg: impl Into<String>, hint: &str) -> Diagnostic {
        match self.peek() {
            Some(tok) => self.syntax_at(tok, msg, hint),
            None => Diagnostic::new(
                "E_SYNTAX",
                "eof",
                self.toks.last().map(|t| t.line).unwrap_or(1),
                self.toks.last().map(|t| t.col).unwrap_or(1),
                msg,
                hint,
            ),
        }
    }
}
