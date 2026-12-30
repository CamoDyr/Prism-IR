//! Expression parser forms for v1.0 profiles.

use crate::ast::BinOp;
use crate::v10::ast::*;
use crate::v10::lex::TokKind;
use crate::v10::parse::Parser;

#[path = "v10_p_expr_atom.rs"]
mod atom;

impl<'a> Parser<'a> {
    pub(crate) fn parse_cb(&mut self) -> String {
        if let Some(s) = self.peek_atom().map(|x| x.to_string()) {
            if !atom::is_number_atom(&s) && s != "true" && s != "false" {
                self.bump();
                return s;
            }
        }
        if matches!(self.peek().map(|t| &t.kind), Some(TokKind::LParen)) {
            let _ = self.parse_expr();
            return String::new();
        }
        if let Some(t) = self.bump() {
            self.err(
                "E_TYPE",
                "callback",
                t.line,
                t.col,
                "Callback must be a named function",
                "Pass a local or imported cap-none function name.",
            );
        }
        String::new()
    }

    pub(crate) fn parse_var(&mut self) -> VExpr {
        let Some(t) = self.peek() else {
            self.err(
                "E_SYNTAX",
                "expression",
                1,
                1,
                "Missing expression",
                "Add an expression.",
            );
            return self.dummy(1, 1, "missing");
        };
        if matches!(t.kind, TokKind::RParen) {
            let (l, c) = (t.line, t.col);
            self.err(
                "E_SYNTAX",
                "form",
                l,
                c,
                "Expected an expression before ')'",
                "Add the missing operand.",
            );
            return self.dummy(l, c, "missing");
        }
        self.parse_expr()
    }

    pub(crate) fn parse_list(&mut self, line: usize, col: usize) -> VExpr {
        let Some(head) = self.peek_atom().map(|s| s.to_string()) else {
            self.err(
                "E_SYNTAX",
                "form",
                line,
                col,
                "Expected form head after '('",
                "Start the list with a known form name.",
            );
            self.skip_to_close();
            self.bump();
            return self.dummy(line, col, "form");
        };
        self.bump();
        let bind_fixed = |p: &mut Self, n: usize| -> Vec<VExpr> {
            let mut v = Vec::new();
            for _ in 0..n {
                v.push(p.parse_var());
            }
            v
        };
        let kind = match head.as_str() {
            "let" => {
                let mut binds = Vec::new();
                if self.expect_open("let bindings").is_some() {
                    while !self.is_rparen() && self.peek().is_some() {
                        let (bl, bc) = match self.expect_open("let binding") {
                            Some(v) => v,
                            None => break,
                        };
                        let Some((name, _, _)) = self.next_atom("let variable") else {
                            self.skip_to_close();
                            self.bump();
                            continue;
                        };
                        let ty = self.parse_type();
                        let init = self.parse_expr();
                        self.expect_close("let binding");
                        binds.push(VLet {
                            name,
                            ty,
                            init,
                            line: bl,
                            col: bc,
                        });
                    }
                    self.expect_close("let bindings");
                }
                let body = self.parse_var();
                self.expect_close("let");
                VExprKind::Let(binds, Box::new(body))
            }
            "if" => {
                let v = bind_fixed(self, 3);
                self.expect_close("if");
                VExprKind::If(
                    Box::new(v[0].clone()),
                    Box::new(v[1].clone()),
                    Box::new(v[2].clone()),
                )
            }
            "ret" => {
                let e = self.parse_var();
                self.expect_close("ret");
                VExprKind::Ret(Box::new(e))
            }
            "not" => {
                let e = self.parse_var();
                self.expect_close("not");
                VExprKind::Not(Box::new(e))
            }
            "and" | "or" => {
                let v = bind_fixed(self, 2);
                let op = if head == "and" { BinOp::And } else { BinOp::Or };
                self.expect_close(&head);
                VExprKind::Bin(op, Box::new(v[0].clone()), Box::new(v[1].clone()))
            }
            "+" | "-" | "*" | "/" | "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                let v = bind_fixed(self, 2);
                let op = match head.as_str() {
                    "+" => BinOp::Add,
                    "-" => BinOp::Sub,
                    "*" => BinOp::Mul,
                    "/" => BinOp::Div,
                    "==" => BinOp::Eq,
                    "!=" => BinOp::Ne,
                    "<" => BinOp::Lt,
                    "<=" => BinOp::Le,
                    ">" => BinOp::Gt,
                    _ => BinOp::Ge,
                };
                self.expect_close(&head);
                VExprKind::Bin(op, Box::new(v[0].clone()), Box::new(v[1].clone()))
            }
            "to-u8" | "to-u16" | "to-u32" | "to-u64" | "to-i32" | "to-i64" | "to-f64" => {
                let e = self.parse_var();
                self.expect_close(&head);
                VExprKind::Cast(head.clone(), Box::new(e))
            }
            "read-file" | "file-exists" => {
                let e = self.parse_var();
                self.expect_close(&head);
                if head == "read-file" {
                    VExprKind::ReadFile(Box::new(e))
                } else {
                    VExprKind::FileExists(Box::new(e))
                }
            }
            "write-file" | "append-file" => {
                let v = bind_fixed(self, 2);
                self.expect_close(&head);
                if head == "write-file" {
                    VExprKind::WriteFile(Box::new(v[0].clone()), Box::new(v[1].clone()))
                } else {
                    VExprKind::AppendFile(Box::new(v[0].clone()), Box::new(v[1].clone()))
                }
            }
            "call" => {
                let Some((name, _, _)) = self.next_atom("call target") else {
                    self.skip_to_close();
                    self.bump();
                    return self.dummy(line, col, &head);
                };
                let mut args = Vec::new();
                while !self.is_rparen() && self.peek().is_some() {
                    args.push(self.parse_expr());
                }
                self.expect_close("call");
                VExprKind::Call(name, args)
            }
            "loop_bounded" => self.parse_loop_kind(line, col),
            "bytes-len" | "len" => {
                let e = self.parse_var();
                self.expect_close(&head);
                if head == "bytes-len" {
                    VExprKind::BytesLen(Box::new(e))
                } else {
                    VExprKind::Len(Box::new(e))
                }
            }
            "byte-at-or" | "get-or" | "set-or" => {
                let v = bind_fixed(self, 3);
                self.expect_close(&head);
                let a = Box::new(v[0].clone());
                let b = Box::new(v[1].clone());
                let c = Box::new(v[2].clone());
                match head.as_str() {
                    "byte-at-or" => VExprKind::ByteAtOr(a, b, c),
                    "get-or" => VExprKind::GetOr(a, b, c),
                    _ => VExprKind::SetOr(a, b, c),
                }
            }
            "array" => {
                let mut elems = Vec::new();
                while !self.is_rparen() && self.peek().is_some() {
                    elems.push(self.parse_expr());
                }
                self.expect_close("array");
                VExprKind::Array(elems)
            }
            "array-cap" => {
                let n = self.parse_usize("E_ARRAY_LEN", "array capacity", 1, 1024);
                let mut elems = Vec::new();
                while !self.is_rparen() && self.peek().is_some() {
                    elems.push(self.parse_expr());
                }
                self.expect_close("array-cap");
                VExprKind::ArrayCap(n.unwrap_or(1), elems)
            }
            "map" | "filter" => {
                let cb = self.parse_cb();
                let arr = self.parse_var();
                self.expect_close(&head);
                if head == "map" {
                    VExprKind::Map(cb, Box::new(arr))
                } else {
                    VExprKind::Filter(cb, Box::new(arr))
                }
            }
            "fold" => {
                let cb = self.parse_cb();
                let init = self.parse_var();
                let arr = self.parse_var();
                self.expect_close("fold");
                VExprKind::Fold(cb, Box::new(init), Box::new(arr))
            }
            _ => {
                self.err(
                    "E_UNKNOWN_FORM",
                    &head,
                    line,
                    col,
                    format!("Unknown expression form '{}'", head),
                    "Use a supported Prism-IR form.",
                );
                self.skip_to_close();
                self.bump();
                return self.dummy(line, col, &head);
            }
        };
        VExpr::new(kind, line, col, head)
    }
}
