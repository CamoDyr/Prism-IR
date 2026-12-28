//! Conservative static contract prover for `prism explain` (interval/three-valued analysis).
//! It proves only textbook facts (type-domain bounds, constants, pre-refined bounds);
//! everything else is reported as runtime-checked. It never replaces runtime asserts.

use std::collections::HashMap;

use crate::ast::*;

#[path = "proof_abs.rs"]
mod proof_abs;
#[path = "proof_eval.rs"]
mod proof_eval;

use proof_abs::Abs;
use proof_eval::{eval, refine_atom};

/// Returns `(proven, reason)`; `proven=false` means emitted as a runtime assertion.
pub fn prove_contract(
    expr: &Expr,
    kind: &str,
    params: &[Param],
    ret: Type,
    pres: &[Contract],
) -> (bool, String) {
    let mut env: HashMap<String, Abs> = params
        .iter()
        .map(|p| (p.name.clone(), Abs::of_type(p.ty)))
        .collect();
    for c in pres {
        refine_atom(&c.expr, &mut env);
    }
    env.insert("result".to_string(), Abs::of_type(ret));
    let value = eval(expr, &env);
    match value.b {
        Some(true) => (
            true,
            format!(
                "interval/type-domain analysis proves this {} predicate true",
                kind.to_lowercase()
            ),
        ),
        Some(false) => (
            false,
            "analysis cannot prove truth (constant false detected); runtime assert remains"
                .to_string(),
        ),
        None => (
            false,
            "intervals/abstract values are not sufficient to prove truth; runtime assert emitted"
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn proven(src: &str) -> bool {
        let r = lex(src);
        let (mut m, d) = parse(&r.tokens);
        assert!(d.is_empty());
        assert!(crate::types::check(&mut m).is_empty());
        let f = &m.functions[0];
        prove_contract(&f.posts[0].expr, "Postcondition", &f.params, f.ret, &f.pres).0
    }

    #[test]
    fn proves_type_domain_and_pre_refined_bounds() {
        assert!(proven(
            "(fn f ((x u32)) -> u32 (cap none) (pre true) (post (>= result 0)) (example (x 1) => 1) x)"
        ));
        assert!(proven(
            "(fn f ((x u32)) -> u32 (cap none) (pre true) (post (>= x 0)) (example (x 1) => 1) x)"
        ));
        assert!(!proven(
            "(fn f ((x u32)) -> u32 (cap none) (pre true) (post (> x 0)) (example (x 1) => 1) x)"
        ));
        assert!(proven(
            "(fn f ((x i64)) -> i64 (cap none) (pre (>= x 5)) (post (>= x 5)) (example (x 6) => 6) x)"
        ));
    }
}
