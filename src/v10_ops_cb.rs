//! map/filter/fold callback operations for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

impl Checker {
    pub(crate) fn check_map(
        &mut self,
        cb: &str,
        a: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let at = self.check_expr(a, None, scope, cond);
        let (t, n) = match at {
            Ty::Arr(t, n) => (*t, n),
            other => {
                self.diag(
                    "E_TYPE",
                    "map",
                    line,
                    col,
                    format!("map expects an array, found {}", other.label()),
                    "Pass a value of type (arr T N).",
                );
                (Ty::U32, 1)
            }
        };
        let mut out = Ty::U32;
        if let Some(sig) = self.get_callback(cb, line, col) {
            if sig.params.len() != 1 || sig.params[0] != t {
                self.diag(
                    "E_TYPE",
                    cb,
                    line,
                    col,
                    format!("Callback '{}' must have signature ({}) -> U", cb, t.label()),
                    "Match the array element type.",
                );
            }
            out = sig.ret.clone();
            self.scalar_elem_ok(&out, line, col);
        }
        (Ty::Arr(Box::new(out), n), a.taint)
    }

    pub(crate) fn check_filter(
        &mut self,
        cb: &str,
        a: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let at = self.check_expr(a, None, scope, cond);
        let (t, n) = match at {
            Ty::Arr(t, n) => (*t, n),
            other => {
                self.diag(
                    "E_TYPE",
                    "filter",
                    line,
                    col,
                    format!("filter expects an array, found {}", other.label()),
                    "Pass a value of type (arr T N).",
                );
                (Ty::U32, 1)
            }
        };
        if let Some(sig) = self.get_callback(cb, line, col) {
            if sig.params.len() != 1 || sig.params[0] != t || sig.ret != Ty::Bool {
                self.diag(
                    "E_TYPE",
                    cb,
                    line,
                    col,
                    format!(
                        "Callback '{}' must have signature ({}) -> bool",
                        cb,
                        t.label()
                    ),
                    "Match the predicate signature.",
                );
            }
        }
        (Ty::Arr(Box::new(t), n), a.taint)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_fold(
        &mut self,
        cb: &str,
        init: &mut VExpr,
        a: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let at = self.check_expr(a, None, scope, cond);
        let (t, _n) = match at {
            Ty::Arr(t, n) => (*t, n),
            other => {
                self.diag(
                    "E_TYPE",
                    "fold",
                    line,
                    col,
                    format!("fold expects an array, found {}", other.label()),
                    "Pass a value of type (arr T N).",
                );
                (Ty::U32, 1)
            }
        };
        let mut acc_ty: Option<Ty> = None;
        if let Some(sig) = self.get_callback(cb, line, col) {
            if sig.params.len() != 2 || sig.params[1] != t || sig.ret != sig.params[0] {
                self.diag(
                    "E_TYPE",
                    cb,
                    line,
                    col,
                    format!(
                        "Callback '{}' must have signature (A, {}) -> A",
                        cb,
                        t.label()
                    ),
                    "Use a pure binary accumulator callback.",
                );
            } else {
                acc_ty = Some(sig.params[0].clone());
            }
        }
        let it = self.check_expr(init, acc_ty.as_ref(), scope, cond);
        if let Some(a_ty) = acc_ty {
            if it != a_ty && it != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &init.node,
                    init.line,
                    init.col,
                    format!(
                        "fold initial value has type {}, expected {}",
                        it.label(),
                        a_ty.label()
                    ),
                    "Use an initial value matching the accumulator type.",
                );
            }
            (a_ty, init.taint || a.taint)
        } else {
            (it, init.taint || a.taint)
        }
    }
}
