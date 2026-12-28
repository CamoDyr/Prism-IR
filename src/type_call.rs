//! Type checking for intra-module (call fn arg...) expressions.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_expr::check_expr;
use crate::ast::{Expr, Type};
use crate::diagnostics::Diagnostic;
use crate::lib_hints::closest_name;
use crate::lib_index::{builtin_form_hint, format_sig};

#[allow(clippy::too_many_arguments)]
pub(super) fn check_call(
    name: &str,
    args: &mut [Expr],
    expected: Option<Type>,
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
            "E_CALL_IN_CONTRACT",
            node,
            line,
            col,
            "Function calls are forbidden inside pre/post contracts",
            "Contracts must remain pure predicates; use (call ...) only in the function body or loop step.",
        ));
        return expected.unwrap_or(Type::I64);
    }
    let compact = ctx.mode.is_compact();
    let sig = match ctx.sigs.get(name) {
        Some(sig) => sig.clone(),
        None => {
            let hint = builtin_form_hint(name, ctx.mode)
                .or_else(|| {
                    ctx.index
                        .and_then(|idx| idx.unknown_call_hint(name, ctx.mode))
                })
                .or_else(|| closest_name(name, ctx.sigs.keys().map(|s| s.as_str()), ctx.mode))
                .unwrap_or_else(|| {
                    if compact {
                        "define it with (fn ...) or import it with (use ...).".to_string()
                    } else {
                        "Define the callee with (fn ...) in the same module or import it with (use ...), and check the spelling.".to_string()
                    }
                });
            diags.push(Diagnostic::new(
                "E_UNKNOWN_FN",
                node,
                line,
                col,
                format!("Unknown function '{}' in call expression", name),
                hint,
            ));
            return expected.unwrap_or(Type::I64);
        }
    };
    let sig_text = format_sig(name, &sig.params, sig.ret, &sig.cap);
    if args.len() != sig.params.len() {
        let hint = if compact {
            format!(
                "{}; expects {} args, got {}",
                sig_text,
                sig.params.len(),
                args.len()
            )
        } else {
            format!(
                "Signature: {}. Pass exactly one argument per declared parameter.",
                sig_text
            )
        };
        diags.push(Diagnostic::new(
            "E_CALL_ARITY",
            node,
            line,
            col,
            format!(
                "Function '{}' expects {} argument(s), got {}",
                name,
                sig.params.len(),
                args.len()
            ),
            hint,
        ));
    }
    let mut type_diag_indices: Vec<usize> = Vec::new();
    let mut arg_types: Vec<Type> = Vec::with_capacity(args.len());
    for (i, arg) in args.iter_mut().enumerate() {
        let want = sig.params.get(i).copied();
        let before = diags.len();
        let ty = check_expr(arg, want, ctx, scope, used, diags);
        arg_types.push(ty);
        let literal_mismatch = diags[before..]
            .iter()
            .any(|d| d.code == "E_LITERAL" && d.message.contains("cannot be used where"));
        if let Some(want_ty) = want {
            if ty != want_ty && ty != Type::Never && diags.len() == before {
                type_diag_indices.push(diags.len());
                let hint = if compact {
                    format!(
                        "{}; arg {} is {}, expected {} (no implicit conversion)",
                        sig_text,
                        i + 1,
                        ty.as_str(),
                        want_ty.as_str()
                    )
                } else {
                    format!(
                        "Signature: {}. Argument {} expects {}, got {}; Prism-IR has no implicit numeric conversions (u32, i64, f64 are distinct). Pass a {} expression or choose a catalog helper that accepts {}.",
                        sig_text,
                        i + 1,
                        want_ty.as_str(),
                        ty.as_str(),
                        want_ty.as_str(),
                        ty.as_str()
                    )
                };
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &arg.node(),
                    arg.line,
                    arg.col,
                    format!(
                        "Argument {} to '{}' has type {}, expected {}",
                        i + 1,
                        name,
                        ty.as_str(),
                        want_ty.as_str()
                    ),
                    hint,
                ));
            } else if literal_mismatch {
                type_diag_indices.push(diags.len());
                let hint = if compact {
                    format!(
                        "{}; arg {} literal type mismatch, expected {}",
                        sig_text,
                        i + 1,
                        want_ty.as_str()
                    )
                } else {
                    format!(
                        "Signature: {}. Argument {} expects {}; pass an expression of the declared parameter type (no implicit literal conversions).",
                        sig_text,
                        i + 1,
                        want_ty.as_str()
                    )
                };
                diags.push(Diagnostic::new(
                    "E_TYPE",
                    &arg.node(),
                    arg.line,
                    arg.col,
                    format!(
                        "Argument {} to '{}' has an incompatible literal type, expected {}",
                        i + 1,
                        name,
                        want_ty.as_str()
                    ),
                    hint,
                ));
            }
        }
    }
    if !type_diag_indices.is_empty() {
        if let Some(index) = ctx.index {
            if let Some(alt) = index.alternatives_for_types(name, &arg_types, ctx.mode) {
                for idx in type_diag_indices {
                    if let Some(d) = diags.get_mut(idx) {
                        if compact {
                            d.hint.push_str(&format!("; try {}", alt));
                        } else {
                            d.hint.push_str(&format!(
                                " Helpers with matching parameter types: {}.",
                                alt
                            ));
                        }
                    }
                }
            }
        }
    }
    sig.ret
}
