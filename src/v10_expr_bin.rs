//! Literal and binary-expression checking for v1.0.

use std::collections::HashMap;

use crate::ast::BinOp;
use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

fn int_range(ty: &Ty) -> Option<(i128, i128)> {
    match ty {
        Ty::U8 => Some((0, 255)),
        Ty::U16 => Some((0, 65535)),
        Ty::U32 => Some((0, 4_294_967_295)),
        Ty::U64 => Some((0, 18_446_744_073_709_551_615)),
        Ty::I32 => Some((-2_147_483_648, 2_147_483_647)),
        Ty::I64 => Some((-9_223_372_036_854_775_808, 9_223_372_036_854_775_807)),
        _ => None,
    }
}

impl Checker {
    pub(crate) fn check_lit(
        &mut self,
        lit: &mut VLit,
        expected: Option<&Ty>,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        match lit {
            VLit::Bool(_) => (Ty::Bool, false),
            VLit::Str(_) => {
                if self.profile.is_sw_gb() {
                    self.diag(
                        "E_SW_GB_TYPE",
                        node,
                        line,
                        col,
                        "String literals are forbidden in sw-gb",
                        "Use (bytes N) and b\"...\".",
                    );
                }
                (Ty::Str, false)
            }
            VLit::Bytes(bytes) => {
                let len = bytes.len();
                match expected {
                    Some(Ty::Bytes { cap, explicit }) => {
                        if len > *cap {
                            self.diag(
                                "E_BYTES_CAP",
                                node,
                                line,
                                col,
                                format!("Byte literal length {} exceeds capacity {}", len, cap),
                                "Use a larger (bytes N) capacity or a shorter literal.",
                            );
                        }
                        (
                            Ty::Bytes {
                                cap: *cap,
                                explicit: *explicit,
                            },
                            false,
                        )
                    }
                    Some(other) => {
                        self.diag(
                            "E_TYPE",
                            node,
                            line,
                            col,
                            format!("Byte literal used where {} is expected", other.label()),
                            "Assign it to (bytes N).",
                        );
                        (other.clone(), false)
                    }
                    None => (
                        Ty::Bytes {
                            cap: len,
                            explicit: true,
                        },
                        false,
                    ),
                }
            }
            VLit::Number(raw) => {
                let is_float = raw.contains('.');
                if is_float {
                    if let Some(exp) = expected {
                        if !matches!(exp, Ty::F64) {
                            self.diag(
                                "E_LITERAL",
                                node,
                                line,
                                col,
                                format!("Float literal '{}' is not valid for {}", raw, exp.label()),
                                "Use an integer literal or cast explicitly.",
                            );
                            return (exp.clone(), false);
                        }
                    }
                    match raw.parse::<f64>() {
                        Ok(v) if v.is_finite() => {}
                        Ok(_) => {
                            self.diag(
                                "E_LITERAL",
                                node,
                                line,
                                col,
                                format!("Float literal '{}' overflows f64", raw),
                                "Use a finite decimal literal within the f64 range.",
                            );
                        }
                        Err(_) => {
                            self.diag(
                                "E_LITERAL",
                                node,
                                line,
                                col,
                                format!("Invalid float literal '{}'", raw),
                                "Use a valid decimal number.",
                            );
                        }
                    }
                    return (Ty::F64, false);
                }
                let val = raw.parse::<i128>().ok();
                if matches!(expected, Some(Ty::F64)) {
                    if val.is_none() {
                        self.diag(
                            "E_LITERAL",
                            node,
                            line,
                            col,
                            format!("Invalid numeric literal '{}'", raw),
                            "Use a valid number.",
                        );
                    }
                    return (Ty::F64, false);
                }
                let target = match expected {
                    Some(t) if t.is_int() => t.clone(),
                    Some(t)
                        if !matches!(t, Ty::Bool | Ty::Str | Ty::Bytes { .. } | Ty::Arr(_, _)) =>
                    {
                        t.clone()
                    }
                    Some(t) => {
                        self.diag(
                            "E_LITERAL",
                            node,
                            line,
                            col,
                            format!("Integer literal '{}' is not valid for {}", raw, t.label()),
                            "Use a matching literal type.",
                        );
                        return (t.clone(), false);
                    }
                    None => Ty::I64,
                };
                if let Some(v) = val {
                    if let Some((lo, hi)) = int_range(&target) {
                        if v < lo || v > hi {
                            self.diag(
                                "E_LITERAL",
                                node,
                                line,
                                col,
                                format!("Literal '{}' is out of range for {}", raw, target.label()),
                                "Use a value within the target type range.",
                            );
                        }
                    }
                } else if target.is_int() {
                    self.diag(
                        "E_LITERAL",
                        node,
                        line,
                        col,
                        format!("Invalid integer literal '{}'", raw),
                        "Use a valid integer literal.",
                    );
                }
                (target, false)
            }
        }
    }

    pub(crate) fn check_bin(
        &mut self,
        op: BinOp,
        l: &mut VExpr,
        r: &mut VExpr,
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond: bool,
    ) -> (Ty, bool) {
        if matches!(op, BinOp::And | BinOp::Or) {
            let lt = self.check_expr(l, Some(&Ty::Bool), scope, cond);
            let right_cond = cond || l.taint || l.escape;
            let rt = self.check_expr(r, Some(&Ty::Bool), scope, right_cond);
            if lt != Ty::Bool && lt != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &l.node,
                    l.line,
                    l.col,
                    "Boolean operand must be bool",
                    "Use a bool expression.",
                );
            }
            if rt != Ty::Bool && rt != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &r.node,
                    r.line,
                    r.col,
                    "Boolean operand must be bool",
                    "Use a bool expression.",
                );
            }
            return (Ty::Bool, l.taint || r.taint || l.escape || r.escape);
        }
        let is_cmp = matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        );
        let exp_num = if !is_cmp {
            expected.filter(|t| t.is_numeric())
        } else {
            None
        };
        let (lt, rt) = if let Some(e) = exp_num {
            let lt = self.check_expr(l, Some(e), scope, cond);
            let rt = self.check_expr(r, Some(e), scope, cond || l.escape);
            (lt, rt)
        } else if matches!(l.kind, VExprKind::Lit(_)) && !matches!(r.kind, VExprKind::Lit(_)) {
            let rt = self.check_expr(r, None, scope, cond);
            let lt = self.check_expr(l, Some(&rt), scope, cond || r.escape);
            (lt, rt)
        } else {
            let lt = self.check_expr(l, None, scope, cond);
            let rt = self.check_expr(r, Some(&lt), scope, cond || l.escape);
            (lt, rt)
        };
        let flow = l.taint || r.taint || l.escape || r.escape;
        if lt != rt {
            self.diag(
                "E_TYPE",
                &l.node,
                l.line,
                l.col,
                format!(
                    "Operator operands have different types {} and {}",
                    lt.label(),
                    rt.label()
                ),
                "Use explicit casts so both operands have the same type.",
            );
        }
        if is_cmp {
            if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
                && !lt.is_numeric()
                && lt != Ty::Never
            {
                self.diag(
                    "E_TYPE",
                    &l.node,
                    l.line,
                    l.col,
                    "Ordering comparison requires numeric operands",
                    "Compare numbers of the same type.",
                );
            }
            (Ty::Bool, flow)
        } else {
            if !lt.is_numeric() && lt != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &l.node,
                    l.line,
                    l.col,
                    "Arithmetic requires numeric operands",
                    "Use numeric types; no implicit numeric casts exist.",
                );
            }
            (lt, flow)
        }
    }
}
