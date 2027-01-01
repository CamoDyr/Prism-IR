//! Array/bytes indexing operations for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

impl Checker {
    pub(crate) fn check_len(
        &mut self,
        a: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let ty = self.check_expr(a, None, scope, cond);
        if !matches!(ty, Ty::Arr(_, _)) && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                "len",
                line,
                col,
                format!("len expects an array, found {}", ty.label()),
                "Pass a value of type (arr T N).",
            );
        }
        (Ty::U32, a.taint || a.escape)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_get_or(
        &mut self,
        a: &mut VExpr,
        i: &mut VExpr,
        d: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let at = self.check_expr(a, None, scope, cond);
        let (elem, n) = match at {
            Ty::Arr(t, n) => (*t, n),
            other => {
                self.diag(
                    "E_TYPE",
                    "get-or",
                    line,
                    col,
                    format!("get-or expects an array, found {}", other.label()),
                    "Pass a value of type (arr T N).",
                );
                (Ty::U32, 1)
            }
        };
        let _ = n;
        let it = self.check_expr(i, Some(&Ty::U32), scope, cond || a.escape);
        if it != Ty::U32 && it != Ty::Never {
            self.diag(
                "E_TYPE",
                &i.node,
                i.line,
                i.col,
                "get-or index must be u32",
                "Use a u32 index.",
            );
        }
        // The default is evaluated eagerly and is treated as controlled by
        // container/index taint as well as by sequencing escape.
        let dt = self.check_expr(
            d,
            Some(&elem),
            scope,
            cond || a.taint || a.escape || i.taint || i.escape,
        );
        if dt != elem && dt != Ty::Never {
            self.diag(
                "E_TYPE",
                &d.node,
                d.line,
                d.col,
                format!(
                    "get-or default has type {}, expected {}",
                    dt.label(),
                    elem.label()
                ),
                "Use a default of the array element type.",
            );
        }
        (
            elem,
            a.taint || i.taint || d.taint || a.escape || i.escape || d.escape,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_set_or(
        &mut self,
        a: &mut VExpr,
        i: &mut VExpr,
        v: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let at = self.check_expr(a, None, scope, cond);
        let (elem, n) = match at {
            Ty::Arr(t, n) => (*t, n),
            other => {
                self.diag(
                    "E_TYPE",
                    "set-or",
                    line,
                    col,
                    format!("set-or expects an array, found {}", other.label()),
                    "Pass a value of type (arr T N).",
                );
                (Ty::U32, 1)
            }
        };
        let it = self.check_expr(i, Some(&Ty::U32), scope, cond || a.escape);
        if it != Ty::U32 && it != Ty::Never {
            self.diag(
                "E_TYPE",
                &i.node,
                i.line,
                i.col,
                "set-or index must be u32",
                "Use a u32 index.",
            );
        }
        let vt = self.check_expr(v, Some(&elem), scope, cond || a.escape || i.escape);
        if vt != elem && vt != Ty::Never {
            self.diag(
                "E_TYPE",
                &v.node,
                v.line,
                v.col,
                format!(
                    "set-or value has type {}, expected {}",
                    vt.label(),
                    elem.label()
                ),
                "Use a value of the array element type.",
            );
        }
        (
            Ty::Arr(Box::new(elem), n),
            a.taint || i.taint || v.taint || a.escape || i.escape || v.escape,
        )
    }

    pub(crate) fn check_bytes_len(
        &mut self,
        b: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let ty = self.check_expr(b, None, scope, cond);
        if !matches!(ty, Ty::Bytes { .. }) && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                "bytes-len",
                line,
                col,
                format!("bytes-len expects (bytes N), found {}", ty.label()),
                "Pass an explicit byte buffer.",
            );
        }
        (Ty::U32, b.taint || b.escape)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_byte_at_or(
        &mut self,
        b: &mut VExpr,
        i: &mut VExpr,
        d: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let bt = self.check_expr(b, None, scope, cond);
        if !matches!(bt, Ty::Bytes { .. }) && bt != Ty::Never {
            self.diag(
                "E_TYPE",
                "byte-at-or",
                line,
                col,
                format!("byte-at-or expects (bytes N), found {}", bt.label()),
                "Pass an explicit byte buffer.",
            );
        }
        let it = self.check_expr(i, Some(&Ty::U32), scope, cond || b.escape);
        if it != Ty::U32 && it != Ty::Never {
            self.diag(
                "E_TYPE",
                &i.node,
                i.line,
                i.col,
                "byte-at-or index must be u32",
                "Use a u32 index.",
            );
        }
        let dt = self.check_expr(
            d,
            Some(&Ty::U8),
            scope,
            cond || b.taint || b.escape || i.taint || i.escape,
        );
        if dt != Ty::U8 && dt != Ty::Never {
            self.diag(
                "E_TYPE",
                &d.node,
                d.line,
                d.col,
                "byte-at-or default must be u8",
                "Use a u8 default.",
            );
        }
        (
            Ty::U8,
            b.taint || i.taint || d.taint || b.escape || i.escape || d.escape,
        )
    }
}
