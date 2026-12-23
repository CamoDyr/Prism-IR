//! Type checking and binding rules for bounded accumulator loops.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_expr::check_expr;
use crate::ast::{LoopExpr, Type};
use crate::diagnostics::Diagnostic;
use crate::literals::is_reserved;

#[allow(clippy::too_many_arguments)]
pub(super) fn check_loop(
    l: &mut LoopExpr,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    line: usize,
    col: usize,
    node: &str,
) -> Type {
    if ctx.in_contract {
        diags.push(Diagnostic::new(
            "E_LOOP_IN_CONTRACT",
            node,
            line,
            col,
            "loop_bounded is forbidden inside pre/post contracts",
            "Contracts must stay transparent predicates; put bounded loops in the function body.",
        ));
        return l.acc_ty;
    }
    if l.index_ty != Type::U32 && l.index_ty != Type::I64 {
        diags.push(Diagnostic::new(
            "E_TYPE",
            node,
            line,
            col,
            format!(
                "Loop index type must be u32 or i64, found {}",
                l.index_ty.as_str()
            ),
            "Use ((i u32) start end) or ((i i64) start end).",
        ));
    }
    if is_reserved(&l.index) {
        diags.push(Diagnostic::new(
            "E_RESERVED_IDENT",
            &l.index,
            line,
            col,
            format!("Loop index name '{}' is reserved", l.index),
            "Rename the loop index; reserved names are result, unsafe, Rust keywords, and __prism_*.",
        ));
    } else if !used.insert(l.index.clone()) {
        diags.push(Diagnostic::new(
            "E_DUPLICATE_BINDING",
            &l.index,
            line,
            col,
            format!("Duplicate binding name '{}'", l.index),
            "Parameters, let bindings, and loop variables in one function must have unique names.",
        ));
    }
    if is_reserved(&l.acc) {
        diags.push(Diagnostic::new(
            "E_RESERVED_IDENT",
            &l.acc,
            line,
            col,
            format!("Loop accumulator name '{}' is reserved", l.acc),
            "Rename the accumulator; reserved names are result, unsafe, Rust keywords, and __prism_*.",
        ));
    } else if !used.insert(l.acc.clone()) {
        diags.push(Diagnostic::new(
            "E_DUPLICATE_BINDING",
            &l.acc,
            line,
            col,
            format!("Duplicate binding name '{}'", l.acc),
            "Parameters, let bindings, and loop variables in one function must have unique names.",
        ));
    }
    check_bound(
        &mut l.start,
        l.index_ty,
        "Loop start",
        ctx,
        scope,
        used,
        diags,
    );
    check_bound(&mut l.end, l.index_ty, "Loop end", ctx, scope, used, diags);
    check_bound(
        &mut l.init,
        l.acc_ty,
        "Loop initializer",
        ctx,
        scope,
        used,
        diags,
    );
    let mut local = scope.clone();
    local.insert(l.index.clone(), l.index_ty);
    local.insert(l.acc.clone(), l.acc_ty);
    check_bound(&mut l.step, l.acc_ty, "Loop step", ctx, &local, used, diags);
    l.acc_ty
}

#[allow(clippy::too_many_arguments)]
fn check_bound(
    e: &mut crate::ast::Expr,
    want: Type,
    label: &str,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    let before = diags.len();
    let got = check_expr(e, Some(want), ctx, scope, used, diags);
    let literal_mismatch = diags[before..]
        .iter()
        .any(|d| d.code == "E_LITERAL" && d.message.contains("cannot be used where"));
    if got != want && got != Type::Never && diags.len() == before {
        diags.push(Diagnostic::new(
            "E_TYPE",
            &e.node(),
            e.line,
            e.col,
            format!(
                "{} has type {}, expected {}",
                label,
                got.as_str(),
                want.as_str()
            ),
            "Make the loop component match its declared type.",
        ));
    } else if literal_mismatch {
        diags.push(Diagnostic::new(
            "E_TYPE",
            &e.node(),
            e.line,
            e.col,
            format!(
                "{} has an incompatible literal type, expected {}",
                label,
                want.as_str()
            ),
            "Make the loop component match its declared type.",
        ));
    }
}
