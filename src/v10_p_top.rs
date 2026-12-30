//! Top-level forms (fn/use/lib) parser for v1.0 profiles.

use crate::v10::ast::*;
use crate::v10::lex::TokKind;
use crate::v10::parse::Parser;

impl<'a> Parser<'a> {
    pub(crate) fn parse_fn(&mut self) -> Option<VFunc> {
        let (line, col) = self.expect_open("function")?;
        self.bump(); // fn
        let (name, nl, nc) = self.next_atom("function name")?;
        self.expect_open("parameter list")?;
        let mut params = Vec::new();
        while !self.is_rparen() && self.peek().is_some() {
            let (pl, pc) = match self.expect_open("parameter") {
                Some(v) => v,
                None => break,
            };
            let Some((pn, _, _)) = self.next_atom("parameter name") else {
                self.skip_form();
                continue;
            };
            let ty = self.parse_type();
            self.expect_close("parameter");
            params.push(VParam {
                name: pn,
                ty,
                line: pl,
                col: pc,
            });
        }
        self.expect_close("parameter list");
        self.expect_keyword("->", "function return arrow");
        let ret = self.parse_type();
        let mut f = VFunc {
            name,
            line: nl,
            col: nc,
            params,
            ret,
            cap: None,
            cap_line: line,
            cap_col: col,
            pres: Vec::new(),
            posts: Vec::new(),
            examples: Vec::new(),
            body: self.dummy(line, col, "body"),
        };
        loop {
            match self.peek_head() {
                Some("cap") => self.parse_cap(&mut f),
                Some("pre") => self.parse_contract(&mut f, true),
                Some("post") => self.parse_contract(&mut f, false),
                Some("example") => self.parse_example(&mut f),
                _ => break,
            }
        }
        let mut body = self.parse_expr();
        body.node = format!("{} body", f.name);
        f.body = body;
        self.expect_close("function");
        Some(f)
    }

    fn parse_cap(&mut self, f: &mut VFunc) {
        let _ = self.expect_open("cap clause");
        self.bump();
        let Some((cap, l, c)) = self.next_atom("capability") else {
            self.skip_to_close();
            return;
        };
        if f.cap.is_some() {
            self.err(
                "E_CAP_DUPLICATE",
                "cap",
                l,
                c,
                "More than one (cap ...) clause",
                "Keep exactly one capability clause.",
            );
        }
        f.cap = Some(cap);
        f.cap_line = l;
        f.cap_col = c;
        self.expect_close("cap clause");
    }

    fn parse_contract(&mut self, f: &mut VFunc, pre: bool) {
        let _ = self.expect_open(if pre { "pre clause" } else { "post clause" });
        let t = self.bump();
        let (line, col) = t.map(|x| (x.line, x.col)).unwrap_or((1, 1));
        let expr = self.parse_expr();
        self.expect_close(if pre { "pre clause" } else { "post clause" });
        let c = VContract { expr, line, col };
        if pre {
            f.pres.push(c);
        } else {
            f.posts.push(c);
        }
    }

    fn parse_example(&mut self, f: &mut VFunc) {
        let _ = self.expect_open("example clause");
        let t = self.bump();
        let (line, col) = t.map(|x| (x.line, x.col)).unwrap_or((1, 1));
        let mut args = Vec::new();
        while !self.is_rparen() && self.peek_atom() != Some("=>") && self.peek().is_some() {
            if self.expect_open("example argument").is_none() {
                break;
            }
            let Some((name, _, _)) = self.next_atom("example parameter") else {
                self.skip_to_close();
                continue;
            };
            let value = self.parse_expr();
            self.expect_close("example argument");
            args.push((name, value));
        }
        self.expect_keyword("=>", "example arrow");
        let expected = self.parse_expr();
        self.expect_close("example clause");
        f.examples.push(VExample {
            args,
            expected,
            line,
            col,
        });
    }

    pub(crate) fn parse_use(&mut self) -> Option<VUse> {
        let (line, col) = self.expect_open("use")?;
        self.bump();
        let t = self.peek()?;
        let lib = match &t.kind {
            TokKind::Str(s) => {
                let v = s.clone();
                self.bump();
                v
            }
            _ => {
                let (l, c) = (t.line, t.col);
                self.err(
                    "E_SYNTAX",
                    "use",
                    l,
                    c,
                    "Expected library name string",
                    "Use (use \"lib\" (fn ...)).",
                );
                self.skip_form();
                return None;
            }
        };
        let mut items = Vec::new();
        while !self.is_rparen() && self.peek().is_some() {
            let (il, ic) = match self.expect_open("use item") {
                Some(v) => v,
                None => break,
            };
            let Some((name, _, _)) = self.next_atom("imported function") else {
                self.skip_to_close();
                continue;
            };
            let alias = if self.peek_atom() == Some("as") {
                self.bump();
                self.next_atom("import alias")
                    .map(|x| x.0)
                    .unwrap_or_else(|| name.clone())
            } else {
                name.clone()
            };
            self.expect_close("use item");
            items.push(VUseItem {
                name,
                alias,
                line: il,
                col: ic,
            });
        }
        self.expect_close("use");
        Some(VUse {
            lib,
            items,
            line,
            col,
        })
    }

    pub(crate) fn parse_lib(&mut self) -> Option<VLib> {
        let (line, col) = self.expect_open("lib")?;
        self.bump();
        let (name, _, _) = self.next_atom("library name")?;
        self.expect_open("export list")?;
        let _ = self.next_atom("export keyword");
        let mut exports = Vec::new();
        while !self.is_rparen() && self.peek().is_some() {
            if let Some((e, _, _)) = self.next_atom("export name") {
                exports.push(e);
            } else {
                self.bump();
            }
        }
        self.expect_close("export list");
        self.expect_close("lib");
        Some(VLib {
            name,
            exports,
            line,
            col,
        })
    }

    pub(crate) fn skip_to_close(&mut self) {
        while let Some(t) = self.peek() {
            if matches!(t.kind, TokKind::RParen) {
                return;
            }
            self.bump();
        }
    }
}
