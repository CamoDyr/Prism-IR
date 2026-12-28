//! Static semantics entry: scopes, contracts, examples, function bodies.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::calls::FnSig;
use crate::diagnostics::Diagnostic;
use crate::literals::validate_literal;
use type_ctx::CheckCtx;

#[path = "type_call.rs"]
mod type_call;
#[path = "type_ctx.rs"]
mod type_ctx;
#[path = "type_expr.rs"]
mod type_expr;
#[path = "type_io.rs"]
mod type_io;
#[path = "type_loop.rs"]
mod type_loop;
#[path = "type_pairs.rs"]
mod type_pairs;

pub fn check(module: &mut Module) -> Vec<Diagnostic> {
    let sigs = crate::calls::signatures(module);
    check_with_sigs(module, &sigs)
}

pub fn check_with_sigs(module: &mut Module, sigs: &HashMap<String, FnSig>) -> Vec<Diagnostic> {
    check_with_sigs_index(module, sigs, None, crate::diagnostics::DiagMode::Full)
}

pub(crate) fn check_with_sigs_index(
    module: &mut Module,
    sigs: &HashMap<String, FnSig>,
    index: Option<&crate::lib_index::LibIndex>,
    mode: crate::diagnostics::DiagMode,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for func in &mut module.functions {
        check_func(func, sigs, index, mode, &mut diags);
    }
    diags
}

fn check_func(
    func: &mut Func,
    sigs: &HashMap<String, FnSig>,
    index: Option<&crate::lib_index::LibIndex>,
    mode: crate::diagnostics::DiagMode,
    diags: &mut Vec<Diagnostic>,
) {
    let ret = func.ret;
    let params_types: HashMap<String, Type> =
        func.params.iter().map(|p| (p.name.clone(), p.ty)).collect();
    let mut used: HashSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    let pre_scope = params_types.clone();
    let contract_ctx = CheckCtx {
        cap: "none",
        ret,
        sigs,
        in_contract: true,
        index,
        mode,
    };
    for c in &mut func.pres {
        check_contract(
            c,
            "Precondition",
            &pre_scope,
            &contract_ctx,
            &mut used,
            diags,
        );
    }
    let mut post_scope = params_types.clone();
    post_scope.insert("result".to_string(), ret);
    for c in &mut func.posts {
        check_contract(
            c,
            "Postcondition",
            &post_scope,
            &contract_ctx,
            &mut used,
            diags,
        );
    }
    let params = &func.params;
    for ex in &func.examples {
        check_example(ex, params, ret, diags);
    }
    let cap = func.caps.first().map(|c| c.name.as_str()).unwrap_or("none");
    let body_ctx = CheckCtx {
        cap,
        ret,
        sigs,
        in_contract: false,
        index,
        mode,
    };
    let before = diags.len();
    let ty = type_expr::check_expr(
        &mut func.body,
        Some(ret),
        &body_ctx,
        &params_types,
        &mut used,
        diags,
    );
    if ty != ret && ty != Type::Never && diags.len() == before {
        diags.push(Diagnostic::new(
            "E_TYPE",
            &func.body.node(),
            func.body.line,
            func.body.col,
            format!(
                "Function '{}' body has type {}, expected {}",
                func.name,
                ty.as_str(),
                ret.as_str()
            ),
            "Make the body produce the declared return type or use (ret ...).",
        ));
    }
}

fn has_ret(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ret(_) => true,
        ExprKind::Let(bindings, body) => bindings.iter().any(|b| has_ret(&b.init)) || has_ret(body),
        ExprKind::If(c, t, el) => has_ret(c) || has_ret(t) || has_ret(el),
        ExprKind::Binary(_, l, r) => has_ret(l) || has_ret(r),
        ExprKind::Not(inner)
        | ExprKind::ToF64(inner)
        | ExprKind::ReadFile(inner)
        | ExprKind::FileExists(inner) => has_ret(inner),
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => has_ret(a) || has_ret(b),
        ExprKind::Call(c) => c.args.iter().any(has_ret),
        ExprKind::Loop(l) => {
            has_ret(&l.start) || has_ret(&l.end) || has_ret(&l.init) || has_ret(&l.step)
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => false,
    }
}

fn check_contract(
    c: &mut Contract,
    label: &str,
    scope: &HashMap<String, Type>,
    ctx: &CheckCtx,
    used: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    let before = diags.len();
    let ty = type_expr::check_expr(&mut c.expr, None, ctx, scope, used, diags);
    if has_ret(&c.expr) {
        diags.push(Diagnostic::new(
            "E_CONTRACT_TYPE",
            &c.node,
            c.line,
            c.col,
            format!("{} expression cannot contain (ret ...)", label),
            "Contracts must be pure bool expressions without ret.",
        ));
    } else if diags.len() == before && ty != Type::Bool {
        diags.push(Diagnostic::new(
            "E_CONTRACT_TYPE",
            &c.node,
            c.line,
            c.col,
            format!(
                "{} expression must have type bool, found {}",
                label,
                ty.as_str()
            ),
            "Use a bool expression such as a comparison or boolean operator.",
        ));
    }
}

fn check_example(ex: &Example, params: &[Param], ret: Type, diags: &mut Vec<Diagnostic>) {
    let shape_ok = if ex.args.len() != params.len() {
        diags.push(Diagnostic::new(
            "E_EXAMPLE",
            &ex.node,
            ex.line,
            ex.col,
            format!(
                "Example has {} argument(s), but the function has {} parameter(s)",
                ex.args.len(),
                params.len()
            ),
            "List every parameter exactly once in declaration order.",
        ));
        false
    } else {
        let mut ok = true;
        for (i, ((name, _), param)) in ex.args.iter().zip(params.iter()).enumerate() {
            if name != &param.name {
                diags.push(Diagnostic::new(
                    "E_EXAMPLE",
                    &ex.node,
                    ex.line,
                    ex.col,
                    format!(
                        "Example argument {} is '{}', expected '{}' in declaration order",
                        i + 1,
                        name,
                        param.name
                    ),
                    "List example arguments in the same order as the function parameters.",
                ));
                ok = false;
                break;
            }
        }
        ok
    };
    if ex.args.len() == params.len() {
        for ((name, lit), param) in ex.args.iter().zip(params.iter()) {
            if name == &param.name {
                if let Err(msg) = validate_literal(lit, param.ty) {
                    diags.push(Diagnostic::new(
                        "E_EXAMPLE",
                        &ex.node,
                        ex.line,
                        ex.col,
                        format!("Example argument for '{}' is invalid: {}", name, msg),
                        format!(
                            "Pass a {} literal for parameter '{}'.",
                            param.ty.as_str(),
                            param.name
                        ),
                    ));
                }
            }
        }
    }
    let _ = shape_ok;
    if let Err(msg) = validate_literal(&ex.expected, ret) {
        diags.push(Diagnostic::new(
            "E_EXAMPLE",
            &ex.node,
            ex.line,
            ex.col,
            format!("Example result is invalid: {}", msg),
            format!(
                "Use an expected literal matching return type {}.",
                ret.as_str()
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn check_src(src: &str) -> Vec<Diagnostic> {
        let r = lex(src);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let (mut m, p) = parse(&r.tokens);
        assert!(p.is_empty(), "{:?}", p);
        check(&mut m)
    }

    #[test]
    fn accepts_adoption_never_and_rejects_contract_type() {
        let ok =
            "(fn f () -> f64 (cap none) (pre true) (post (>= result 0.0)) (example => 1) (+ 1 2))";
        assert!(check_src(ok).is_empty());
        let never = "(fn g ((a i64)) -> i64 (cap none) (pre true) (post true) (example (a 1) => 1) (if true (ret a) (ret a)))";
        assert!(check_src(never).is_empty());
        let bad = "(fn h ((x u32)) -> u32 (cap none) (pre x) (post true) (example (x 1) => 1) x)";
        let d = check_src(bad);
        assert_eq!(d[0].code, "E_CONTRACT_TYPE");
    }
}
