//! Capability-aware checking for v0.2 filesystem expressions.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_expr::check_expr;
use crate::ast::{Expr, Type};
use crate::diagnostics::Diagnostic;

fn can_read(cap: &str) -> bool {
    matches!(cap, "fs_read" | "fs_write")
}

#[allow(clippy::too_many_arguments)]
fn require_cap(
    allowed: bool,
    ctx: &CheckCtx,
    form: &str,
    needed: &str,
    line: usize,
    col: usize,
    node: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if !allowed {
        diags.push(Diagnostic::new(
            "E_CAP_DENIED",
            node,
            line,
            col,
            format!(
                "'{}' requires capability {}, but this context has (cap {})",
                form, needed, ctx.cap
            ),
            "Use (cap fs_read) or (cap fs_write) in the function declaration; contracts and pure functions keep (cap none).",
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn expect_str(
    expr: &mut Expr,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    what: &str,
) {
    let before = diags.len();
    let ty = check_expr(expr, Some(Type::Str), ctx, scope, used, diags);
    if ty != Type::Str && diags.len() == before {
        diags.push(Diagnostic::new(
            "E_TYPE",
            &expr.node(),
            expr.line,
            expr.col,
            format!("{} requires a str expression, found {}", what, ty.as_str()),
            "Pass a str path or content value.",
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_read(
    arg: &mut Expr,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    line: usize,
    col: usize,
    node: &str,
) -> Type {
    require_cap(
        can_read(ctx.cap),
        ctx,
        "read-file",
        "fs_read or fs_write",
        line,
        col,
        node,
        diags,
    );
    expect_str(arg, ctx, scope, used, diags, "read-file");
    Type::Str
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_exists(
    arg: &mut Expr,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    line: usize,
    col: usize,
    node: &str,
) -> Type {
    require_cap(
        can_read(ctx.cap),
        ctx,
        "file-exists",
        "fs_read or fs_write",
        line,
        col,
        node,
        diags,
    );
    expect_str(arg, ctx, scope, used, diags, "file-exists");
    Type::Bool
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_write(
    form: &str,
    path: &mut Expr,
    content: &mut Expr,
    ctx: &CheckCtx,
    scope: &HashMap<String, Type>,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    line: usize,
    col: usize,
    node: &str,
) -> Type {
    require_cap(
        ctx.cap == "fs_write",
        ctx,
        form,
        "fs_write",
        line,
        col,
        node,
        diags,
    );
    expect_str(path, ctx, scope, used, diags, form);
    expect_str(content, ctx, scope, used, diags, form);
    Type::Bool
}
