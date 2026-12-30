//! Recursive-descent parser for Prism-IR v1.0 profiles.

use crate::diagnostics::Diagnostic;
use crate::v10::ast::*;
use crate::v10::lex::{Tok, TokKind};
use crate::v10::profile::Profile;

#[path = "v10_p_expr.rs"]
mod p_expr;
#[path = "v10_p_loop.rs"]
mod p_loop;
#[path = "v10_p_top.rs"]
mod p_top;
#[path = "v10_p_type.rs"]
mod p_type;

pub(crate) struct Parser<'a> {
    pub toks: &'a [Tok],
    pub pos: usize,
    pub profile: Profile,
    pub errors: Vec<Diagnostic>,
    pub depth: usize,
}

pub fn parse(toks: &[Tok], profile: Profile) -> (VModule, Vec<Diagnostic>) {
    let mut p = Parser {
        toks,
        pos: 0,
        profile,
        errors: Vec::new(),
        depth: 0,
    };
    let module = p.parse_module();
    (module, p.errors)
}

impl<'a> Parser<'a> {
    pub(crate) fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }
    pub(crate) fn peek_n(&self, n: usize) -> Option<&'a Tok> {
        self.toks.get(self.pos + n)
    }
    pub(crate) fn bump(&mut self) -> Option<&'a Tok> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    pub(crate) fn is_rparen(&self) -> bool {
        matches!(self.peek().map(|t| &t.kind), Some(TokKind::RParen))
    }
    pub(crate) fn peek_atom(&self) -> Option<&'a str> {
        match self.peek().map(|t| &t.kind) {
            Some(TokKind::Atom(s)) => Some(s.as_str()),
            _ => None,
        }
    }
    pub(crate) fn peek_head(&self) -> Option<&'a str> {
        if !matches!(self.peek().map(|t| &t.kind), Some(TokKind::LParen)) {
            return None;
        }
        match self.peek_n(1).map(|t| &t.kind) {
            Some(TokKind::Atom(s)) => Some(s.as_str()),
            _ => None,
        }
    }
    pub(crate) fn err(
        &mut self,
        code: &str,
        node: &str,
        line: usize,
        col: usize,
        msg: impl Into<String>,
        hint: impl Into<String>,
    ) {
        self.errors
            .push(Diagnostic::new(code, node, line, col, msg, hint));
    }
    pub(crate) fn expect_open(&mut self, what: &str) -> Option<(usize, usize)> {
        if matches!(self.peek().map(|t| &t.kind), Some(TokKind::LParen)) {
            let t = self.bump().unwrap();
            return Some((t.line, t.col));
        }
        let (line, col) = self.peek().map(|t| (t.line, t.col)).unwrap_or((1, 1));
        self.err(
            "E_SYNTAX",
            what,
            line,
            col,
            format!("Expected '(' for {}", what),
            "Add the missing '(' or fix the form.",
        );
        None
    }
    pub(crate) fn expect_close(&mut self, what: &str) {
        if self.is_rparen() {
            self.bump();
            return;
        }
        let (line, col) = self.peek().map(|t| (t.line, t.col)).unwrap_or((1, 1));
        self.err(
            "E_PAREN",
            what,
            line,
            col,
            format!("Expected ')' to close {}", what),
            "Add the missing ')' before the end of the form.",
        );
    }
    pub(crate) fn next_atom(&mut self, what: &str) -> Option<(String, usize, usize)> {
        let t = self.peek()?;
        if let TokKind::Atom(s) = &t.kind {
            let out = (s.clone(), t.line, t.col);
            self.bump();
            return Some(out);
        }
        let (line, col) = (t.line, t.col);
        self.err(
            "E_SYNTAX",
            what,
            line,
            col,
            format!("Expected atom for {}", what),
            "Provide an identifier or keyword here.",
        );
        None
    }
    pub(crate) fn expect_keyword(&mut self, kw: &str, what: &str) {
        match self.peek() {
            Some(t) if matches!(&t.kind, TokKind::Atom(s) if s == kw) => {
                self.bump();
            }
            Some(t) => {
                let (l, c) = (t.line, t.col);
                self.err(
                    "E_SYNTAX",
                    what,
                    l,
                    c,
                    format!("Expected '{}' in {}", kw, what),
                    format!("Add '{}' in the expected position.", kw),
                );
            }
            None => self.err(
                "E_SYNTAX",
                what,
                1,
                1,
                format!("Unexpected end of file; expected '{}'", kw),
                "Complete the form.",
            ),
        }
    }
    pub(crate) fn parse_usize(
        &mut self,
        code: &str,
        what: &str,
        min: usize,
        max: usize,
    ) -> Option<usize> {
        let t = self.peek()?;
        if let TokKind::Atom(s) = &t.kind {
            if let Ok(v) = s.parse::<usize>() {
                if v >= min && v <= max {
                    self.bump();
                    return Some(v);
                }
                let (l, c) = (t.line, t.col);
                self.err(
                    code,
                    s,
                    l,
                    c,
                    format!("{} {} is outside {}..={}", what, v, min, max),
                    format!("Use a literal integer in {}..={}.", min, max),
                );
                self.bump();
                return None;
            }
        }
        let (l, c) = (t.line, t.col);
        self.err(
            code,
            what,
            l,
            c,
            format!("{} must be a literal integer", what),
            format!("Use a literal integer in {}..={}.", min, max),
        );
        if matches!(t.kind, TokKind::Atom(_)) {
            self.bump();
        }
        None
    }
    pub(crate) fn skip_form(&mut self) {
        let mut depth = 0usize;
        while let Some(t) = self.peek() {
            match t.kind {
                TokKind::LParen => depth += 1,
                TokKind::RParen => {
                    self.bump();
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return;
                    }
                    continue;
                }
                _ => {}
            }
            self.bump();
            if depth == 0 {
                return;
            }
        }
    }
    pub(crate) fn dummy(&self, line: usize, col: usize, node: &str) -> VExpr {
        VExpr::new(
            VExprKind::Lit(VLit::Bool(false)),
            line,
            col,
            node.to_string(),
        )
    }

    fn parse_module(&mut self) -> VModule {
        let mut module = VModule::empty();
        while self.pos < self.toks.len() {
            if !matches!(self.peek().map(|t| &t.kind), Some(TokKind::LParen)) {
                let t = self.bump().unwrap();
                self.err(
                    "E_SYNTAX",
                    "module",
                    t.line,
                    t.col,
                    "Top-level form must be a list",
                    "Wrap top-level fn/use/lib forms in parentheses.",
                );
                continue;
            }
            match self.peek_head() {
                Some("fn") => {
                    if let Some(f) = self.parse_fn() {
                        module.functions.push(f);
                    }
                }
                Some("use") => {
                    if let Some(u) = self.parse_use() {
                        module.uses.push(u);
                    }
                }
                Some("lib") => {
                    if let Some(l) = self.parse_lib() {
                        module.lib = Some(l);
                    }
                }
                Some(other) => {
                    let (l, c) = self.peek().map(|t| (t.line, t.col)).unwrap_or((1, 1));
                    self.err(
                        "E_SYNTAX",
                        other,
                        l,
                        c,
                        format!("Unknown top-level form '{}'", other),
                        "Only fn, use, and lib are allowed at top level.",
                    );
                    self.skip_form();
                }
                None => {
                    let (l, c) = self.peek().map(|t| (t.line, t.col)).unwrap_or((1, 1));
                    self.err(
                        "E_SYNTAX",
                        "module",
                        l,
                        c,
                        "Empty or malformed top-level list",
                        "Use (fn ...), (use ...), or (lib ...).",
                    );
                    self.skip_form();
                }
            }
        }
        module
    }
}
