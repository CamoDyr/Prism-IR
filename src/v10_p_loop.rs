//! `loop_bounded` parser for v1.0 profiles.

use crate::v10::ast::{VExprKind, VLoop};
use crate::v10::parse::Parser;

impl<'a> Parser<'a> {
    pub(crate) fn parse_loop_kind(&mut self, _line: usize, _col: usize) -> VExprKind {
        let index = self.parse_loop_index();
        let acc = self.parse_loop_acc();
        let max_steps = self.parse_loop_max();
        let step = self.parse_expr();
        self.expect_close("loop_bounded");
        let (index, index_ty, start, end) = index;
        let (acc, acc_ty, init) = acc;
        VExprKind::Loop(Box::new(VLoop {
            index,
            index_ty,
            start,
            end,
            acc,
            acc_ty,
            init,
            max_steps,
            step,
        }))
    }

    fn parse_loop_index(
        &mut self,
    ) -> (
        String,
        crate::v10::ast::Ty,
        crate::v10::ast::VExpr,
        crate::v10::ast::VExpr,
    ) {
        let (l, c) = self.expect_open("loop index binding").unwrap_or((1, 1));
        let name = if self.expect_open("loop index spec").is_some() {
            let Some((n, _, _)) = self.next_atom("loop index name") else {
                self.skip_to_close();
                self.expect_close("loop index spec");
                self.expect_close("loop index binding");
                return (
                    "i".into(),
                    crate::v10::ast::Ty::U32,
                    self.dummy(l, c, "loop"),
                    self.dummy(l, c, "loop"),
                );
            };
            let ty = self.parse_type();
            self.expect_close("loop index spec");
            (n, ty)
        } else {
            ("i".into(), crate::v10::ast::Ty::U32)
        };
        let start = self.parse_expr();
        let end = self.parse_expr();
        self.expect_close("loop index binding");
        (name.0, name.1, start, end)
    }

    fn parse_loop_acc(&mut self) -> (String, crate::v10::ast::Ty, crate::v10::ast::VExpr) {
        let (l, c) = self
            .expect_open("loop accumulator binding")
            .unwrap_or((1, 1));
        let name = if self.expect_open("loop accumulator spec").is_some() {
            let Some((n, _, _)) = self.next_atom("loop accumulator name") else {
                self.skip_to_close();
                self.expect_close("loop accumulator spec");
                self.expect_close("loop accumulator binding");
                return (
                    "acc".into(),
                    crate::v10::ast::Ty::U32,
                    self.dummy(l, c, "loop"),
                );
            };
            let ty = self.parse_type();
            self.expect_close("loop accumulator spec");
            (n, ty)
        } else {
            ("acc".into(), crate::v10::ast::Ty::U32)
        };
        let init = self.parse_expr();
        self.expect_close("loop accumulator binding");
        (name.0, name.1, init)
    }

    fn parse_loop_max(&mut self) -> u32 {
        let _ = self.expect_open("max_steps binding");
        if self.peek_atom() == Some("max_steps") {
            self.bump();
        } else {
            let (l, c) = self.peek().map(|t| (t.line, t.col)).unwrap_or((1, 1));
            self.err(
                "E_LOOP_BOUND",
                "max_steps",
                l,
                c,
                "Expected (max_steps N)",
                "Use a literal max_steps in 1..=100000.",
            );
        }
        let n = self
            .parse_usize("E_LOOP_BOUND", "max_steps", 1, 100_000)
            .unwrap_or(1);
        self.expect_close("max_steps binding");
        n as u32
    }
}
