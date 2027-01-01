//! Call and loop expression checking for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

impl Checker {
    pub(crate) fn check_io_cap(&mut self, need: &str, line: usize, col: usize, node: &str) {
        if self.profile.is_sw_gb() {
            self.diag(
                "E_SW_GB_CAP",
                node,
                line,
                col,
                format!(
                    "Filesystem operation requiring {} is forbidden in sw-gb",
                    need
                ),
                "sw-gb only allows pure cap none functions.",
            );
            return;
        }
        let ok = match need {
            "fs_read" => matches!(self.current_cap.as_str(), "fs_read" | "fs_write"),
            _ => self.current_cap == "fs_write",
        };
        if !ok {
            self.diag(
                "E_CAP_DENIED",
                node,
                line,
                col,
                format!(
                    "Capability '{}' is insufficient for {}",
                    self.current_cap, need
                ),
                "Declare the required capability or remove the operation.",
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_call(
        &mut self,
        name: &str,
        args: &mut [VExpr],
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let sig = self.sigs.get(name).cloned();
        let mut arg_taint = false;
        let mut arg_escape = false;
        let callee_writes = self.taint.writes.get(name).copied().unwrap_or(false);
        let result = if let Some(s) = &sig {
            if !s.is_imported {
                self.add_edge(name);
            }
            if s.cap != "none" {
                if self.profile.is_sw_gb() {
                    self.diag(
                        "E_SW_GB_CAP",
                        name,
                        line,
                        col,
                        format!("Call to '{}' requires capability {} in sw-gb", name, s.cap),
                        "sw-gb only permits cap none calls.",
                    );
                } else if !self.cap_allows(&s.cap) {
                    self.diag(
                        "E_CAP_DENIED",
                        name,
                        line,
                        col,
                        format!(
                            "Caller capability '{}' cannot cover callee '{}' ({})",
                            self.current_cap, name, s.cap
                        ),
                        "Raise the caller capability or use a pure callee.",
                    );
                }
            }
            if args.len() != s.params.len() {
                self.diag(
                    "E_CALL_ARITY",
                    name,
                    line,
                    col,
                    format!(
                        "Function '{}' expects {} argument(s), got {}",
                        name,
                        s.params.len(),
                        args.len()
                    ),
                    "Match the declared arity.",
                );
            }
            for (i, a) in args.iter_mut().enumerate() {
                let exp = s.params.get(i).cloned();
                let at = self.check_expr(a, exp.as_ref(), scope, cond || arg_escape);
                if let Some(e) = exp {
                    if at != e && at != Ty::Never {
                        self.diag(
                            "E_TYPE",
                            &a.node,
                            a.line,
                            a.col,
                            format!(
                                "Argument {} of '{}' has type {}, expected {}",
                                i + 1,
                                name,
                                at.label(),
                                e.label()
                            ),
                            "Pass an argument of the declared type.",
                        );
                    }
                }
                arg_taint |= a.taint;
                arg_escape |= a.escape;
            }
            let ret_taint = self.taint.ret.get(name).copied().unwrap_or(false);
            (s.ret.clone(), arg_taint || ret_taint || arg_escape)
        } else {
            self.diag(
                "E_UNKNOWN_FN",
                name,
                line,
                col,
                format!("Unknown function '{}'", name),
                "Declare the function or import it via (use ...).",
            );
            for a in args.iter_mut() {
                let _ = self.check_expr(a, None, scope, cond || arg_escape);
                arg_taint |= a.taint;
                arg_escape |= a.escape;
            }
            (
                expected.cloned().unwrap_or(Ty::U32),
                arg_taint || arg_escape,
            )
        };
        if (cond || arg_escape) && callee_writes {
            self.diag(
                "E_TAINT_IMPLICIT",
                node,
                line,
                col,
                format!(
                    "File write in called function '{}' is controlled by tainted data",
                    name
                ),
                "Do not call effectful functions under a branch controlled by read-file data.",
            );
        }
        result
    }

    fn cap_allows(&self, need: &str) -> bool {
        match need {
            "fs_read" => matches!(self.current_cap.as_str(), "fs_read" | "fs_write"),
            "fs_write" => self.current_cap == "fs_write",
            _ => true,
        }
    }

    pub(crate) fn check_loop(
        &mut self,
        l: &mut VLoop,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
    ) -> (Ty, bool) {
        if !l.index_ty.is_int() {
            self.diag(
                "E_LOOP_BOUND",
                &l.index,
                l.start.line,
                l.start.col,
                "Loop index type must be an integer",
                "Use u32 or i64 for the loop index.",
            );
        }
        let st = self.check_expr(&mut l.start, Some(&l.index_ty), scope, cond);
        let en = self.check_expr(&mut l.end, Some(&l.index_ty), scope, cond || l.start.escape);
        if st != l.index_ty && st != Ty::Never {
            self.diag(
                "E_LOOP_BOUND",
                "loop_bounded",
                l.start.line,
                l.start.col,
                "Loop start type mismatch",
                "Match the loop index type.",
            );
        }
        if en != l.index_ty && en != Ty::Never {
            self.diag(
                "E_LOOP_BOUND",
                "loop_bounded",
                l.end.line,
                l.end.col,
                "Loop end type mismatch",
                "Match the loop index type.",
            );
        }
        let it = self.check_expr(
            &mut l.init,
            Some(&l.acc_ty),
            scope,
            cond || l.start.escape || l.end.escape,
        );
        if it != l.acc_ty && it != Ty::Never {
            self.diag(
                "E_LOOP_BOUND",
                "loop_bounded",
                l.init.line,
                l.init.col,
                "Loop initial accumulator type mismatch",
                "Match the accumulator type.",
            );
        }
        if l.index == l.acc || scope.contains_key(&l.index) || scope.contains_key(&l.acc) {
            self.diag(
                "E_DUPLICATE_BINDING",
                "loop_bounded",
                l.start.line,
                l.start.col,
                "Loop index and accumulator must be fresh, distinct bindings",
                "Rename the loop index or accumulator to a unique name.",
            );
        }
        let mut inner = scope.clone();
        inner.insert(
            l.index.clone(),
            VarInfo {
                ty: l.index_ty.clone(),
                taint: l.start.taint || l.end.taint,
            },
        );
        inner.insert(
            l.acc.clone(),
            VarInfo {
                ty: l.acc_ty.clone(),
                taint: l.init.taint || l.start.escape || l.end.escape,
            },
        );
        let step_cond = cond
            || l.start.taint
            || l.end.taint
            || l.init.taint
            || l.start.escape
            || l.end.escape
            || l.init.escape;
        let step_ty = self.check_expr(&mut l.step, Some(&l.acc_ty), &mut inner, step_cond);
        if step_ty != l.acc_ty && step_ty != Ty::Never {
            self.diag(
                "E_LOOP_BOUND",
                "loop_bounded",
                l.step.line,
                l.step.col,
                "Loop step type mismatch",
                "Match the accumulator type.",
            );
        }
        (
            l.acc_ty.clone(),
            l.init.taint
                || l.start.taint
                || l.end.taint
                || l.step.taint
                || l.start.escape
                || l.end.escape
                || l.init.escape
                || l.step.escape,
        )
    }
}
