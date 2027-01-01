//! Control-flow, cast and I/O expression checking for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

impl Checker {
    pub(crate) fn check_let(
        &mut self,
        binds: &mut [VLet],
        body: &mut VExpr,
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
    ) -> (Ty, bool) {
        let mut escaped = false;
        for b in binds.iter_mut() {
            let bind_cond = cond_tainted || escaped;
            let ty = self.check_expr(&mut b.init, Some(&b.ty), scope, bind_cond);
            escaped |= b.init.escape;
            if ty != b.ty && ty != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &b.name,
                    b.line,
                    b.col,
                    format!(
                        "Binding '{}' has type {}, expected {}",
                        b.name,
                        ty.label(),
                        b.ty.label()
                    ),
                    "Use a matching initializer or explicit cast.",
                );
            }
            if scope.contains_key(&b.name) {
                self.diag(
                    "E_DUPLICATE_BINDING",
                    &b.name,
                    b.line,
                    b.col,
                    format!("Duplicate binding '{}'", b.name),
                    "Use a unique let variable name.",
                );
            }
            scope.insert(
                b.name.clone(),
                VarInfo {
                    ty: b.ty.clone(),
                    taint: b.init.taint,
                },
            );
        }
        let bty = self.check_expr(body, expected, scope, cond_tainted || escaped);
        (bty, body.taint || escaped)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_if(
        &mut self,
        c: &mut VExpr,
        t: &mut VExpr,
        el: &mut VExpr,
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let cty = self.check_expr(c, Some(&Ty::Bool), scope, cond_tainted);
        if cty != Ty::Bool && cty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                c.line,
                c.col,
                "if condition must be bool",
                "Use a bool condition.",
            );
        }
        let branch_cond = cond_tainted || c.taint || c.escape;
        let t_empty_cap = matches!(&t.kind, VExprKind::ArrayCap(_, elems) if elems.is_empty());
        let (tty, ety) = if expected.is_none() && t_empty_cap {
            let ety = self.check_expr(el, None, scope, branch_cond);
            let tty = self.check_expr(t, Some(&ety), scope, branch_cond);
            (tty, ety)
        } else {
            let tty = self.check_expr(t, expected, scope, branch_cond);
            let else_expected = if tty == Ty::Never {
                expected
            } else {
                Some(&tty)
            };
            let ety = self.check_expr(el, else_expected, scope, branch_cond);
            (tty, ety)
        };
        let rty = if tty == Ty::Never {
            ety.clone()
        } else {
            tty.clone()
        };
        if ety != tty && ety != Ty::Never && tty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                line,
                col,
                format!("if branches have types {} and {}", tty.label(), ety.label()),
                "Make both branches return the same type.",
            );
        }
        (
            rty,
            c.taint || t.taint || el.taint || t.escape || el.escape || c.escape,
        )
    }

    pub(crate) fn check_ret(
        &mut self,
        inner: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
    ) -> (Ty, bool) {
        let ret = self.current_ret.clone();
        let _ = self.check_expr(inner, Some(&ret), scope, cond_tainted);
        (Ty::Never, inner.taint || cond_tainted || inner.escape)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_not(
        &mut self,
        inner: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let ty = self.check_expr(inner, Some(&Ty::Bool), scope, cond_tainted);
        if ty != Ty::Bool && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                line,
                col,
                "not expects bool",
                "Apply not to a bool expression.",
            );
        }
        (Ty::Bool, inner.taint || inner.escape)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_cast(
        &mut self,
        target: &str,
        inner: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let t = match target {
            "to-u8" => Ty::U8,
            "to-u16" => Ty::U16,
            "to-u32" => Ty::U32,
            "to-u64" => Ty::U64,
            "to-i32" => Ty::I32,
            "to-i64" => Ty::I64,
            "to-f64" => Ty::F64,
            _ => Ty::U32,
        };
        let src = self.check_expr(inner, None, scope, cond_tainted);
        if !src.is_numeric() && src != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                line,
                col,
                format!(
                    "Conversion {} expects a numeric value, found {}",
                    target,
                    src.label()
                ),
                "Cast a numeric expression.",
            );
        }
        (t, inner.taint || inner.escape)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_read_file(
        &mut self,
        arg: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let ty = self.check_expr(arg, Some(&Ty::Str), scope, cond_tainted);
        if ty != Ty::Str && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                arg.line,
                arg.col,
                "read-file path must be str",
                "Pass a string path.",
            );
        }
        if arg.taint {
            self.diag(
                "E_TAINT_PATH",
                node,
                arg.line,
                arg.col,
                "Tainted data may not flow into a read-file path",
                "Use a fixed trusted path.",
            );
        }
        self.check_io_cap("fs_read", line, col, node);
        (Ty::Str, true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_write_file(
        &mut self,
        a: &mut VExpr,
        b: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let aty = self.check_expr(a, Some(&Ty::Str), scope, cond_tainted);
        let bty = self.check_expr(b, Some(&Ty::Str), scope, cond_tainted || a.escape);
        let write_cond = cond_tainted || a.escape || b.escape;
        if aty != Ty::Str && aty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                a.line,
                a.col,
                "write-file path must be str",
                "Pass a string path.",
            );
        }
        if bty != Ty::Str && bty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                b.line,
                b.col,
                "write-file content must be str",
                "Pass string content.",
            );
        }
        if a.taint {
            self.diag(
                "E_TAINT_PATH",
                node,
                a.line,
                a.col,
                "Tainted data may not flow into a write path",
                "Use a fixed trusted path.",
            );
        }
        if write_cond {
            self.diag(
                "E_TAINT_IMPLICIT",
                node,
                line,
                col,
                "File write is controlled by tainted data",
                "Branch on a trusted argument instead of read-file data.",
            );
        }
        self.check_io_cap("fs_write", line, col, node);
        (Ty::Bool, true)
    }
}
