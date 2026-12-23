//! Type checking for intra-module (call fn arg...) expressions.

use std::collections::{HashMap, HashSet};

use super::type_ctx::CheckCtx;
use super::type_expr::check_expr;
use crate::ast::{Expr, Type};
use crate::diagnostics::Diagnostic;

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
    let sig = match ctx.sigs.get(name) {
        Some(sig) => sig.clone(),
        None => {
            diags.push(Diagnostic::new(
                "E_UNKNOWN_FN",
                node,
                line,
                col,
                format!("Unknown function '{}' in call expression", name),
                "Define the callee with (fn ...) in the same module or import it with (use ...), and check the spelling.",
            ));
            return expected.unwrap_or(Type::I64);
        }
    };
    if args.len() != sig.params.len() {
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
            "Pass exactly one argument per declared parameter.",
        ));
    }
    for (i, arg) in args.iter_mut().enumerate() {
        let want = sig.params.get(i).copied();
        let before = diags.len();
        let want_ty = want;
        let ty = check_expr(arg, want, ctx, scope, used, diags);
        let literal_mismatch = diags[before..]
            .iter()
            .any(|d| d.code == "E_LITERAL" && d.message.contains("cannot be used where"));
        if let Some(want_ty) = want_ty {
            if ty != want_ty && ty != Type::Never && diags.len() == before {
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
                    "Pass an expression of the declared parameter type.",
                ));
            } else if literal_mismatch {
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
                    "Pass an expression of the declared parameter type.",
                ));
            }
        }
    }
    sig.ret
}
