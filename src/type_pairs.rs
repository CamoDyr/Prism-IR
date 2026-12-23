//! Literal typing and binary operator operand pair checks.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_expr::check_expr;
use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::literals::{float_fits, int_fits};

pub(super) fn check_lit(
    lit: &Literal,
    expected: Option<Type>,
    line: usize,
    col: usize,
    node: &str,
    diags: &mut Vec<Diagnostic>,
) -> Type {
    match &lit.kind {
        LitKind::Number(raw) if raw.contains('.') => {
            if let Some(exp) = expected {
                if exp != Type::F64 {
                    diags.push(Diagnostic::new(
                        "E_LITERAL",
                        node,
                        line,
                        col,
                        format!(
                            "Float literal {} cannot be used where {} is expected",
                            raw,
                            exp.as_str()
                        ),
                        "Float literals always have type f64; use to-f64 or an integer literal.",
                    ));
                    return exp;
                }
            }
            if let Err(msg) = float_fits(raw) {
                diags.push(Diagnostic::new(
                    "E_LITERAL",
                    node,
                    line,
                    col,
                    msg,
                    "Use a finite f64 literal.",
                ));
            }
            Type::F64
        }
        LitKind::Number(raw) => {
            let target = match expected {
                Some(Type::U32) => Type::U32,
                Some(Type::I64) => Type::I64,
                Some(Type::F64) => Type::F64,
                Some(other) => {
                    diags.push(Diagnostic::new(
                        "E_LITERAL",
                        node,
                        line,
                        col,
                        format!(
                            "Integer literal {} cannot be used where {} is expected",
                            raw,
                            other.as_str()
                        ),
                        "Use an integer or numeric type for this literal.",
                    ));
                    return other;
                }
                None => Type::I64,
            };
            if let Err(msg) = int_fits(raw, target) {
                diags.push(Diagnostic::new(
                    "E_LITERAL",
                    node,
                    line,
                    col,
                    msg,
                    "Use an integer literal within the target type range.",
                ));
            }
            target
        }
        LitKind::Bool(_) => check_scalar(Type::Bool, expected, line, col, node, diags),
        LitKind::Str(_) => check_scalar(Type::Str, expected, line, col, node, diags),
    }
}

fn check_scalar(
    actual: Type,
    expected: Option<Type>,
    line: usize,
    col: usize,
    node: &str,
    diags: &mut Vec<Diagnostic>,
) -> Type {
    if let Some(exp) = expected {
        if exp != actual {
            diags.push(Diagnostic::new(
                "E_TYPE",
                node,
                line,
                col,
                format!("Expected {}, found {}", exp.as_str(), actual.as_str()),
                format!("Use a {} expression here.", exp.as_str()),
            ));
            return exp;
        }
    }
    actual
}

fn is_int_lit(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Lit(lit) if lit.is_int_literal())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_numeric_pair(
    l: &mut Expr,
    r: &mut Expr,
    expected_num: Option<Type>,
    ctx: &CheckCtx,
    line: usize,
    col: usize,
    node: &str,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) -> Type {
    let before = diags.len();
    let (l_int, r_int) = (is_int_lit(l), is_int_lit(r));
    if l_int && r_int {
        let t = expected_num.unwrap_or(Type::I64);
        check_expr(l, Some(t), ctx, scope, used, diags);
        check_expr(r, Some(t), ctx, scope, used, diags);
        return t;
    }
    if l_int || r_int {
        let (lit, other) = if l_int { (l, &mut *r) } else { (r, &mut *l) };
        let other_ty = check_expr(other, expected_num, ctx, scope, used, diags);
        if other_ty.is_numeric() {
            check_expr(lit, Some(other_ty), ctx, scope, used, diags);
            return other_ty;
        }
        check_expr(lit, expected_num, ctx, scope, used, diags);
        if diags.len() == before {
            diags.push(Diagnostic::new(
                "E_TYPE",
                node,
                line,
                col,
                format!(
                    "Numeric operator requires numeric operands, found {}",
                    other_ty.as_str()
                ),
                "Use operands of one numeric type in {u32, i64, f64}.",
            ));
        }
        return expected_num.unwrap_or(Type::I64);
    }
    let lt = check_expr(l, expected_num, ctx, scope, used, diags);
    let rt = check_expr(r, expected_num, ctx, scope, used, diags);
    if lt.is_numeric() && rt.is_numeric() && lt == rt {
        return lt;
    }
    if diags.len() == before {
        diags.push(Diagnostic::new(
            "E_TYPE",
            node,
            line,
            col,
            format!(
                "Numeric operator requires operands of one numeric type, found {} and {}",
                lt.as_str(),
                rt.as_str()
            ),
            "Use operands of one numeric type in {u32, i64, f64}; use to-f64 for conversions.",
        ));
    }
    expected_num.unwrap_or(if lt.is_numeric() { lt } else { Type::I64 })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_equality_pair(
    l: &mut Expr,
    r: &mut Expr,
    ctx: &CheckCtx,
    line: usize,
    col: usize,
    node: &str,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    let before = diags.len();
    let (l_int, r_int) = (is_int_lit(l), is_int_lit(r));
    let (lt, rt) = if l_int && !r_int {
        let rt = check_expr(r, None, ctx, scope, used, diags);
        let et = if rt.is_numeric() { Some(rt) } else { None };
        (check_expr(l, et, ctx, scope, used, diags), rt)
    } else if r_int && !l_int {
        let lt = check_expr(l, None, ctx, scope, used, diags);
        let et = if lt.is_numeric() { Some(lt) } else { None };
        (lt, check_expr(r, et, ctx, scope, used, diags))
    } else {
        (
            check_expr(l, None, ctx, scope, used, diags),
            check_expr(r, None, ctx, scope, used, diags),
        )
    };
    if lt != rt && diags.len() == before {
        diags.push(Diagnostic::new(
            "E_TYPE",
            node,
            line,
            col,
            format!(
                "Equality operator requires operands of the same type, found {} and {}",
                lt.as_str(),
                rt.as_str()
            ),
            "Compare values of the same type; use to-f64 for numeric conversions.",
        ));
    }
}
