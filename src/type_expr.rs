//! Bidirectional expression type checker for Prism-IR.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_pairs::{check_equality_pair, check_lit, check_numeric_pair};
use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::literals::is_reserved;

pub(super) fn check_expr(
    expr: &mut Expr,
    expected: Option<Type>,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) -> Type {
    let line = expr.line;
    let col = expr.col;
    let node = expr.node();
    let ty = match &mut expr.kind {
        ExprKind::Lit(lit) => check_lit(lit, expected, line, col, &node, diags),
        ExprKind::Ident(name) => {
            if let Some(t) = scope.get(name) {
                *t
            } else {
                if is_reserved(name) {
                    diags.push(Diagnostic::new(
                        "E_RESERVED_IDENT",
                        name,
                        line,
                        col,
                        format!("Identifier '{}' is reserved", name),
                        "Rename it; reserved names are result, unsafe, and Rust keywords. 'result' is valid only in post.",
                    ));
                } else {
                    diags.push(Diagnostic::new(
                        "E_UNBOUND",
                        name,
                        line,
                        col,
                        format!("Unknown identifier '{}'", name),
                        format!(
                            "Declare '{}' as a parameter or in a let binding before use.",
                            name
                        ),
                    ));
                }
                expected.unwrap_or(Type::I64)
            }
        }
        ExprKind::Let(bindings, body) => {
            let mut local = scope.clone();
            for b in bindings.iter_mut() {
                let before = diags.len();
                let init_ty = check_expr(&mut b.init, Some(b.ty), ctx, &local, used, diags);
                if init_ty != b.ty && init_ty != Type::Never && diags.len() == before {
                    diags.push(Diagnostic::new(
                        "E_TYPE",
                        &b.init.node(),
                        b.init.line,
                        b.init.col,
                        format!(
                            "Let initializer for '{}' has type {}, expected {}",
                            b.name,
                            init_ty.as_str(),
                            b.ty.as_str()
                        ),
                        "Change the initializer or the binding type annotation.",
                    ));
                }
                if is_reserved(&b.name) {
                    diags.push(Diagnostic::new(
                        "E_RESERVED_IDENT",
                        &b.node,
                        b.line,
                        b.col,
                        format!("Binding name '{}' is reserved", b.name),
                        "Rename the binding; reserved names are result, unsafe, and Rust keywords.",
                    ));
                }
                if !used.insert(b.name.clone()) {
                    diags.push(Diagnostic::new(
                        "E_DUPLICATE_BINDING",
                        &b.node,
                        b.line,
                        b.col,
                        format!("Duplicate binding name '{}'", b.name),
                        "Parameters and let bindings in one function must have unique names.",
                    ));
                }
                local.insert(b.name.clone(), b.ty);
            }
            check_expr(body, expected, ctx, &local, used, diags)
        }
        ExprKind::If(cond, then_e, else_e) => {
            let before = diags.len();
            let cty = check_expr(cond, Some(Type::Bool), ctx, scope, used, diags);
            if cty != Type::Bool && diags.len() == before {
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &cond.node(),
                    cond.line,
                    cond.col,
                    format!("If condition must have type bool, found {}", cty.as_str()),
                    "Use a bool expression as the if condition.",
                ));
            }
            let before_b = diags.len();
            let lt = check_expr(then_e, expected, ctx, scope, used, diags);
            let rt = check_expr(else_e, expected, ctx, scope, used, diags);
            if lt == Type::Never && rt == Type::Never {
                Type::Never
            } else if lt == Type::Never {
                rt
            } else if rt == Type::Never || lt == rt {
                lt
            } else {
                if diags.len() == before_b {
                    diags.push(Diagnostic::new(
                        "E_TYPE",
                        &node,
                        line,
                        col,
                        format!(
                            "If branches have different types: {} and {}",
                            lt.as_str(),
                            rt.as_str()
                        ),
                        "Make both branches produce the same type.",
                    ));
                }
                lt
            }
        }
        ExprKind::Ret(inner) => {
            let before = diags.len();
            let inner_ty = check_expr(inner, Some(ctx.ret), ctx, scope, used, diags);
            if inner_ty != ctx.ret && inner_ty != Type::Never && diags.len() == before {
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &inner.node(),
                    inner.line,
                    inner.col,
                    format!(
                        "Return value has type {}, expected {}",
                        inner_ty.as_str(),
                        ctx.ret.as_str()
                    ),
                    "Make the returned expression match the function return type.",
                ));
            }
            Type::Never
        }
        ExprKind::Binary(op, l, r) => {
            let op = *op;
            if op.is_arith() {
                let exp_num = expected.filter(|t| t.is_numeric());
                check_numeric_pair(l, r, exp_num, ctx, line, col, &node, scope, used, diags)
            } else if op.is_ord() {
                check_numeric_pair(l, r, None, ctx, line, col, &node, scope, used, diags);
                Type::Bool
            } else if op.is_eq() {
                check_equality_pair(l, r, ctx, line, col, &node, scope, used, diags);
                Type::Bool
            } else {
                let before = diags.len();
                let lt = check_expr(l, Some(Type::Bool), ctx, scope, used, diags);
                let rt = check_expr(r, Some(Type::Bool), ctx, scope, used, diags);
                if diags.len() == before && (lt != Type::Bool || rt != Type::Bool) {
                    diags.push(Diagnostic::new(
                        "E_TYPE",
                        &node,
                        line,
                        col,
                        format!(
                            "Operator '{}' requires bool operands, found {} and {}",
                            op.symbol(),
                            lt.as_str(),
                            rt.as_str()
                        ),
                        "Use bool expressions on both sides.",
                    ));
                }
                Type::Bool
            }
        }
        ExprKind::Not(inner) => {
            let before = diags.len();
            let it = check_expr(inner, Some(Type::Bool), ctx, scope, used, diags);
            if it != Type::Bool && diags.len() == before {
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &node,
                    line,
                    col,
                    format!(
                        "Operator 'not' requires a bool operand, found {}",
                        it.as_str()
                    ),
                    "Use a bool expression.",
                ));
            }
            Type::Bool
        }
        ExprKind::ToF64(inner) => {
            let before = diags.len();
            let it = check_expr(inner, None, ctx, scope, used, diags);
            if !it.is_numeric() && diags.len() == before {
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &node,
                    line,
                    col,
                    format!(
                        "to-f64 requires a numeric operand (u32, i64, f64), found {}",
                        it.as_str()
                    ),
                    "Convert only numeric values with to-f64.",
                ));
            }
            Type::F64
        }
        ExprKind::ReadFile(arg) => {
            super::type_io::check_read(arg, ctx, scope, used, diags, line, col, &node)
        }
        ExprKind::FileExists(arg) => {
            super::type_io::check_exists(arg, ctx, scope, used, diags, line, col, &node)
        }
        ExprKind::WriteFile(path, content) => super::type_io::check_write(
            "write-file",
            path,
            content,
            ctx,
            scope,
            used,
            diags,
            line,
            col,
            &node,
        ),
        ExprKind::AppendFile(path, content) => super::type_io::check_write(
            "append-file",
            path,
            content,
            ctx,
            scope,
            used,
            diags,
            line,
            col,
            &node,
        ),
        ExprKind::Call(c) => super::type_call::check_call(
            &c.name,
            &mut c.args,
            expected,
            ctx,
            scope,
            used,
            diags,
            line,
            col,
            &node,
        ),
        ExprKind::Loop(l) => {
            super::type_loop::check_loop(l, ctx, scope, used, diags, line, col, &node)
        }
    };
    expr.ty = Some(ty);
    ty
}
