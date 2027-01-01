//! Strict example validation for v1.0 functions.

use std::collections::HashMap;

use crate::v10::ast::*;

use super::{Checker, VarInfo};

fn is_example_value(e: &VExpr) -> bool {
    match &e.kind {
        VExprKind::Lit(_) => true,
        VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
            elems.iter().all(is_example_value)
        }
        _ => false,
    }
}

fn canonical_number(raw: &str) -> String {
    if let Ok(v) = raw.parse::<i128>() {
        return format!("i:{}", v);
    }
    if let Ok(v) = raw.parse::<f64>() {
        if v == 0.0 {
            return "i:0".into();
        }
        if v.fract() == 0.0 && v.abs() < 170141183460469231731687303715884105728.0 {
            return format!("i:{}", v as i128);
        }
        return format!("f:{:016x}", v.to_bits());
    }
    format!("n:{}", raw)
}

fn canonical_value(e: &VExpr) -> Option<String> {
    match &e.kind {
        VExprKind::Lit(lit) => Some(match lit {
            VLit::Number(raw) => canonical_number(raw),
            VLit::Str(s) => format!("s:{:?}", s),
            VLit::Bytes(b) => format!("b:{:?}", b),
            VLit::Bool(b) => format!("bool:{}", b),
        }),
        VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
            let mut parts = Vec::new();
            for elem in elems {
                parts.push(canonical_value(elem)?);
            }
            Some(format!("a:[{}]", parts.join(",")))
        }
        _ => None,
    }
}

fn example_key(ex: &VExample) -> Option<(String, String)> {
    let mut args = Vec::new();
    for (name, val) in &ex.args {
        args.push(format!("{}={}", name, canonical_value(val)?));
    }
    Some((args.join(","), canonical_value(&ex.expected)?))
}

impl Checker {
    pub(crate) fn check_examples(&mut self, f: &mut VFunc, params: &HashMap<String, VarInfo>) {
        if f.examples.is_empty() {
            self.diag(
                "E_EXAMPLE_MISSING",
                &f.name,
                f.line,
                f.col,
                "Missing (example ...) clause",
                "Add at least one example with literal arguments and a literal expected value.",
            );
        }
        let mut seen_examples: HashMap<String, String> = HashMap::new();
        for ex in &f.examples {
            if let Some((args, expected)) = example_key(ex) {
                match seen_examples.get(&args) {
                    Some(previous) if previous == &expected => self.diag(
                        "E_EXAMPLE",
                        &f.name,
                        ex.line,
                        ex.col,
                        "Duplicate example with identical arguments and expected value",
                        "Remove the duplicate example or use different literal arguments.",
                    ),
                    Some(_) => self.diag(
                        "E_EXAMPLE",
                        &f.name,
                        ex.line,
                        ex.col,
                        "Conflicting examples with identical arguments but different expected values",
                        "Examples with the same literal arguments must expect the same value.",
                    ),
                    None => {
                        seen_examples.insert(args, expected);
                    }
                }
            }
        }
        for ex in &mut f.examples {
            let names_match = ex.args.len() == f.params.len()
                && ex
                    .args
                    .iter()
                    .zip(f.params.iter())
                    .all(|((name, _), p)| name.as_str() == p.name.as_str());
            if !names_match {
                self.diag(
                    "E_EXAMPLE",
                    &f.name,
                    ex.line,
                    ex.col,
                    "Example arguments must list every parameter once, in declaration order",
                    "Provide every function parameter once, in the order it is declared.",
                );
            }
            for (name, val) in &mut ex.args {
                if !is_example_value(val) {
                    self.diag(
                        "E_EXAMPLE",
                        name,
                        val.line,
                        val.col,
                        "Example argument values must be literals",
                        "Use a literal, byte literal, array or array-cap of literals; calls and I/O are forbidden in examples.",
                    );
                    continue;
                }
                let Some(p) = params.get(name) else {
                    self.diag(
                        "E_EXAMPLE",
                        name,
                        ex.line,
                        ex.col,
                        format!("Example references unknown parameter '{}'", name),
                        "Use parameter names declared by the function.",
                    );
                    continue;
                };
                let expected_ty = p.ty.clone();
                let mut empty = HashMap::new();
                let ty = self.check_expr(val, Some(&expected_ty), &mut empty, false);
                if ty != expected_ty && ty != Ty::Never {
                    self.diag(
                        "E_TYPE",
                        name,
                        val.line,
                        val.col,
                        format!(
                            "Example argument '{}' has type {}, expected {}",
                            name,
                            ty.label(),
                            expected_ty.label()
                        ),
                        "Use a literal matching the parameter type.",
                    );
                }
            }
            if !is_example_value(&ex.expected) {
                self.diag(
                    "E_EXAMPLE",
                    &f.name,
                    ex.expected.line,
                    ex.expected.col,
                    "Example expected value must be a literal",
                    "Use a literal, byte literal, array or array-cap of literals; calls and I/O are forbidden in examples.",
                );
                continue;
            }
            let ret_ty = f.ret.clone();
            let mut empty = HashMap::new();
            let ety = self.check_expr(&mut ex.expected, Some(&ret_ty), &mut empty, false);
            if ety != ret_ty && ety != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &f.name,
                    ex.expected.line,
                    ex.expected.col,
                    format!(
                        "Example expected type {} does not match return type {}",
                        ety.label(),
                        ret_ty.label()
                    ),
                    "Use a literal of the return type.",
                );
            }
        }
    }
}
