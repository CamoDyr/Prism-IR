//! Core expression type checking and taint propagation for v1.0.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

#[path = "v10_expr_bin.rs"]
mod bin;
#[path = "v10_expr_call.rs"]
mod call;
#[path = "v10_expr_ctl.rs"]
mod ctl;
#[path = "v10_expr_io.rs"]
mod io;

fn expr_escape(e: &VExpr, cond: bool) -> bool {
    match &e.kind {
        VExprKind::Ret(x) => cond || x.escape,
        VExprKind::Let(bs, body) => bs.iter().any(|b| b.init.escape) || body.escape,
        VExprKind::If(c, t, el) => c.escape || t.escape || el.escape,
        VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => x.escape,
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            a.escape || b.escape
        }
        VExprKind::Call(_, xs) | VExprKind::Array(xs) | VExprKind::ArrayCap(_, xs) => {
            xs.iter().any(|x| x.escape)
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            a.escape || b.escape || c.escape
        }
        VExprKind::Map(_, x) | VExprKind::Filter(_, x) => x.escape,
        VExprKind::Fold(_, i, a) => i.escape || a.escape,
        VExprKind::Loop(l) => l.start.escape || l.end.escape || l.init.escape || l.step.escape,
        VExprKind::Lit(_) | VExprKind::Ident(_) => false,
    }
}

impl Checker {
    pub(crate) fn check_expr(
        &mut self,
        e: &mut VExpr,
        expected: Option<&Ty>,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
    ) -> Ty {
        let line = e.line;
        let col = e.col;
        let node = e.node.clone();
        if self.in_contract {
            let code = match &e.kind {
                VExprKind::Call(_, _) => Some("E_CALL_IN_CONTRACT"),
                VExprKind::Loop(_) => Some("E_LOOP_IN_CONTRACT"),
                VExprKind::Ret(_) => Some("E_CONTRACT_TYPE"),
                VExprKind::Map(_, _) | VExprKind::Filter(_, _) | VExprKind::Fold(_, _, _) => {
                    Some("E_CALL_IN_CONTRACT")
                }
                VExprKind::ReadFile(_)
                | VExprKind::WriteFile(_, _)
                | VExprKind::AppendFile(_, _)
                | VExprKind::FileExists(_) => Some("E_CAP_DENIED"),
                _ => None,
            };
            if let Some(c) = code {
                self.diag(
                    c,
                    &node,
                    line,
                    col,
                    "This form is forbidden in pre/post contracts",
                    "Contracts must be pure bool expressions.",
                );
            }
        }
        let (ty, taint) = match &mut e.kind {
            VExprKind::Lit(lit) => self.check_lit(lit, expected, line, col, &node),
            VExprKind::Ident(name) => match scope.get(name) {
                Some(v) => (v.ty.clone(), v.taint),
                None => {
                    self.diag(
                        "E_UNBOUND",
                        name,
                        line,
                        col,
                        format!("Unknown identifier '{}'", name),
                        "Declare the variable in scope.",
                    );
                    (Ty::U32, false)
                }
            },
            VExprKind::Let(binds, body) => {
                let mut inner = scope.clone();
                self.check_let(binds, body, expected, &mut inner, cond_tainted)
            }
            VExprKind::If(c, t, el) => {
                self.check_if(c, t, el, expected, scope, cond_tainted, line, col, &node)
            }
            VExprKind::Ret(inner) => self.check_ret(inner, scope, cond_tainted),
            VExprKind::Not(inner) => self.check_not(inner, scope, cond_tainted, line, col, &node),
            VExprKind::Bin(op, l, r) => self.check_bin(*op, l, r, expected, scope, cond_tainted),
            VExprKind::Cast(target, inner) => {
                self.check_cast(target, inner, scope, cond_tainted, line, col, &node)
            }
            VExprKind::ReadFile(arg) => {
                self.check_read_file(arg, scope, cond_tainted, line, col, &node)
            }
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
                self.check_write_file(a, b, scope, cond_tainted, line, col, &node)
            }
            VExprKind::FileExists(arg) => {
                self.check_file_exists(arg, scope, cond_tainted, line, col, &node)
            }
            VExprKind::Call(name, args) => {
                self.check_call(name, args, expected, scope, cond_tainted, line, col, &node)
            }
            VExprKind::Loop(l) => self.check_loop(l, scope, cond_tainted),
            VExprKind::BytesLen(x) => self.check_bytes_len(x, scope, cond_tainted, line, col),
            VExprKind::ByteAtOr(b, i, d) => {
                self.check_byte_at_or(b, i, d, scope, cond_tainted, line, col)
            }
            VExprKind::Array(elems) => {
                self.check_array(elems, expected, scope, cond_tainted, line, col)
            }
            VExprKind::ArrayCap(n, elems) => {
                self.check_array_cap(*n, elems, expected, scope, cond_tainted, line, col)
            }
            VExprKind::Len(a) => self.check_len(a, scope, cond_tainted, line, col),
            VExprKind::GetOr(a, i, d) => self.check_get_or(a, i, d, scope, cond_tainted, line, col),
            VExprKind::SetOr(a, i, v) => self.check_set_or(a, i, v, scope, cond_tainted, line, col),
            VExprKind::Map(cb, a) => self.check_map(cb, a, scope, cond_tainted, line, col),
            VExprKind::Filter(cb, a) => self.check_filter(cb, a, scope, cond_tainted, line, col),
            VExprKind::Fold(cb, init, a) => {
                self.check_fold(cb, init, a, scope, cond_tainted, line, col)
            }
        };
        e.escape = expr_escape(e, cond_tainted);
        if let Some(exp) = expected {
            if &ty != exp && ty != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &node,
                    line,
                    col,
                    format!(
                        "Expression has type {}, expected {}",
                        ty.label(),
                        exp.label()
                    ),
                    "Use the expected type or add an explicit conversion.",
                );
            }
        }
        e.ty = Some(ty.clone());
        e.taint = taint;
        ty
    }
}
