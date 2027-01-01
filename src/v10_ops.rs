//! Array, bytes and callback operation checking for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, FuncSig, VarInfo};

#[path = "v10_ops_cb.rs"]
mod cb;
#[path = "v10_ops_index.rs"]
mod index;

impl Checker {
    pub(crate) fn get_callback(&mut self, name: &str, line: usize, col: usize) -> Option<FuncSig> {
        if name.is_empty() {
            self.diag(
                "E_TYPE",
                "callback",
                line,
                col,
                "Callback must be a named function, not a lambda or expression",
                "Pass a local or imported function name with cap none.",
            );
            return None;
        }
        let Some(sig) = self.sigs.get(name).cloned() else {
            self.diag(
                "E_UNKNOWN_FN",
                name,
                line,
                col,
                format!("Unknown callback function '{}'", name),
                "Declare or import a cap-none callback function.",
            );
            return None;
        };
        if sig.cap != "none" {
            if self.profile.is_sw_gb() {
                self.diag(
                    "E_SW_GB_CAP",
                    name,
                    line,
                    col,
                    format!("Callback '{}' must have cap none in sw-gb", name),
                    "Use a pure cap-none callback.",
                );
            } else {
                self.diag(
                    "E_CAP_DENIED",
                    name,
                    line,
                    col,
                    format!(
                        "Callback '{}' has capability {}; callbacks must be cap none",
                        name, sig.cap
                    ),
                    "Use a pure cap-none callback.",
                );
            }
        }
        if !sig.is_imported {
            self.add_edge(name);
        }
        Some(sig)
    }

    pub(crate) fn scalar_elem_ok(&mut self, ty: &Ty, line: usize, col: usize) {
        if matches!(ty, Ty::Arr(_, _)) {
            self.diag(
                "E_ARRAY_NESTED",
                "arr",
                line,
                col,
                "Nested arrays are forbidden",
                "Use scalar array elements.",
            );
        } else if !ty.is_scalar() {
            self.diag(
                "E_ARRAY_ELEM",
                "arr",
                line,
                col,
                format!("Array element type {} is not scalar", ty.label()),
                "Use u8/u16/u32/u64/i32/i64/f64/bool elements.",
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn infer_element(
        &mut self,
        elems: &mut [VExpr],
        expected_t: Option<Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
        cap: usize,
    ) -> (Ty, bool) {
        let mut taint = false;
        let mut escape = false;
        let had_expected = expected_t.is_some();
        let t = if let Some(t) = expected_t {
            t
        } else if let Some(first) = elems.first_mut() {
            let ty = self.check_expr(first, None, scope, cond);
            taint |= first.taint;
            escape |= first.escape;
            ty
        } else {
            Ty::U32
        };
        self.scalar_elem_ok(&t, line, col);
        for (i, e) in elems.iter_mut().enumerate() {
            if i == 0 && !had_expected {
                continue;
            }
            let et = self.check_expr(e, Some(&t), scope, cond || escape);
            if et != t && et != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &e.node,
                    e.line,
                    e.col,
                    format!(
                        "Array element has type {}, expected {}",
                        et.label(),
                        t.label()
                    ),
                    "Use elements of the same scalar type.",
                );
            }
            taint |= e.taint;
            escape |= e.escape;
        }
        let _ = cap;
        (t, taint || escape)
    }

    pub(crate) fn check_array(
        &mut self,
        elems: &mut [VExpr],
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let k = elems.len();
        if k == 0 || k > 1024 {
            self.diag(
                "E_ARRAY_LEN",
                "array",
                line,
                col,
                format!("Array length {} is invalid; expected 1..=1024", k),
                "Provide 1..=1024 elements.",
            );
        }
        let exp_t = match expected {
            Some(Ty::Arr(t, n)) => {
                if *n != k {
                    self.diag(
                        "E_TYPE",
                        "array",
                        line,
                        col,
                        format!("Array length {} does not match expected capacity {}", k, n),
                        "Use array-cap for a smaller logical length.",
                    );
                }
                Some((**t).clone())
            }
            Some(other) => {
                self.diag(
                    "E_TYPE",
                    "array",
                    line,
                    col,
                    format!("Expected {}, found array", other.label()),
                    "Use an array value where (arr T N) is expected.",
                );
                None
            }
            None => None,
        };
        let (t, taint) = self.infer_element(elems, exp_t, scope, cond, line, col, k.max(1));
        let cap = if k == 0 { 1 } else { k };
        (Ty::Arr(Box::new(t), cap), taint)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_array_cap(
        &mut self,
        n: usize,
        elems: &mut [VExpr],
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
    ) -> (Ty, bool) {
        let k = elems.len();
        if k > n {
            self.diag(
                "E_ARRAY_LEN",
                "array-cap",
                line,
                col,
                format!("Array has {} elements, exceeding capacity {}", k, n),
                "Use at most N elements.",
            );
        }
        let (exp_t, exp_n) = match expected {
            Some(Ty::Arr(t, en)) => {
                if *en != n {
                    self.diag(
                        "E_TYPE",
                        "array-cap",
                        line,
                        col,
                        format!("Capacity {} does not match expected capacity {}", n, en),
                        "Make capacity match the expected array type.",
                    );
                }
                (Some((**t).clone()), Some(*en))
            }
            Some(other) => {
                self.diag(
                    "E_TYPE",
                    "array-cap",
                    line,
                    col,
                    format!("Expected {}, found array-cap", other.label()),
                    "Use an array value where (arr T N) is expected.",
                );
                (None, None)
            }
            None => (None, None),
        };
        let _ = exp_n;
        if k == 0 && exp_t.is_none() {
            self.diag(
                "E_TYPE",
                "array-cap",
                line,
                col,
                "Cannot infer element type for an empty array-cap",
                "Provide an expected array type such as (arr u32 8) in let/argument/return.",
            );
            return (Ty::Arr(Box::new(Ty::U32), n), false);
        }
        let (t, taint) = self.infer_element(elems, exp_t, scope, cond, line, col, n);
        (Ty::Arr(Box::new(t), n), taint)
    }
}
