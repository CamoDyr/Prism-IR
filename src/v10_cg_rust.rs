//! Rust code generation for v10 (std) and sw-gb (no_std, Result ABI).

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::profile::Profile;

use crate::v10::cg::runtime::RUNTIME_BASE;
use crate::v10::cg::runtime_cast::RUNTIME_CAST;
use crate::v10::cg::runtime_std::RUNTIME_STD;
use crate::v10::cg::util::{rust_const, rust_ty};

pub struct RustGen {
    pub(crate) profile: Profile,
    pub(crate) counter: usize,
}

impl RustGen {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            counter: 0,
        }
    }

    pub(crate) fn fresh(&mut self, base: &str) -> String {
        self.counter += 1;
        format!("__{}_{}", base, self.counter)
    }

    pub(crate) fn with_fuel_name(&self, name: &str) -> String {
        format!("{}_with_fuel", name)
    }

    fn condition(&mut self, conds: &[VContract], env: &HashMap<String, String>) -> String {
        if conds.is_empty() {
            return "true".into();
        }
        conds
            .iter()
            .map(|c| format!("({})", self.expr(&c.expr, env)))
            .collect::<Vec<_>>()
            .join(" && ")
    }

    fn args_const(&self, f: &VFunc, ex: &VExample) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for p in &f.params {
            let (_, val) = ex.args.iter().find(|(n, _)| n == &p.name)?;
            out.push(rust_const(val, &p.ty, self.profile)?);
        }
        Some(out)
    }

    fn emit_function(&mut self, f: &VFunc) -> String {
        let is_gb = self.profile.is_sw_gb();
        let mut env = HashMap::new();
        let mut params = Vec::new();
        for p in &f.params {
            let name = format!("p_{}", p.name);
            env.insert(p.name.clone(), name.clone());
            params.push(format!("{}: {}", name, rust_ty(&p.ty, self.profile)));
        }
        let ret_ty = rust_ty(&f.ret, self.profile);
        let pre = self.condition(&f.pres, &env);
        let mut post_env = env.clone();
        post_env.insert("result".into(), "result".into());
        let post = self.condition(&f.posts, &post_env);
        let body_expr = self.expr(&f.body, &env);
        let body_code = if matches!(f.body.kind, VExprKind::Ret(_)) {
            body_expr
        } else {
            format!("Ok({})", body_expr)
        };
        let with_fuel = self.with_fuel_name(&f.name);
        let mut sig_params = params.clone();
        sig_params.push("fuel: &mut u64".into());
        sig_params.push("depth: u32".into());
        let mut out = String::new();
        if is_gb {
            let call_args = {
                let mut v = f
                    .params
                    .iter()
                    .map(|p| format!("p_{}", p.name))
                    .collect::<Vec<_>>();
                v.push("&mut fuel".into());
                v.push("0".into());
                v.join(", ")
            };
            out.push_str(&format!(
                "pub fn {}({}) -> Result<{}, PrismError> {{\n",
                f.name,
                params.join(", "),
                ret_ty
            ));
            out.push_str("    let mut fuel: u64 = 100_000;\n");
            out.push_str(&format!("    {}({})\n}}\n", with_fuel, call_args));
        } else {
            let mut sig = params.clone();
            sig.push("fuel: &mut u64".into());
            out.push_str(&format!(
                "pub fn {}({}) -> {} {{\n",
                f.name,
                sig.join(", "),
                ret_ty
            ));
            out.push_str(&format!(
                "    match {}({}, fuel, 0) {{\n        Ok(v) => v,\n        Err(e) => prism_panic(e),\n    }}\n}}\n",
                with_fuel,
                f.params.iter().map(|p| format!("p_{}", p.name)).collect::<Vec<_>>().join(", ")
            ));
        }
        out.push_str(&format!(
            "pub fn {}({}) -> Result<{}, PrismError> {{\n",
            with_fuel,
            sig_params.join(", "),
            ret_ty
        ));
        out.push_str(
            "    if depth > 64 {\n        return Err(PrismError::DepthExceeded);\n    }\n",
        );
        out.push_str("    prism_charge(fuel, 1)?;\n");
        out.push_str(&format!(
            "    if !({}) {{\n        return Err(PrismError::Precondition);\n    }}\n",
            pre
        ));
        out.push_str(&format!(
            "    let result: {} = (|fuel: &mut u64| -> Result<{}, PrismError> {{ {} }})(fuel)?;\n",
            ret_ty, ret_ty, body_code
        ));
        out.push_str(&format!(
            "    if !({}) {{\n        return Err(PrismError::Postcondition);\n    }}\n",
            post
        ));
        out.push_str("    Ok(result)\n}\n");
        out
    }

    fn emit_tests(&mut self, module: &VModule) -> String {
        let is_gb = self.profile.is_sw_gb();
        let mut out = String::from("\n#[cfg(test)]\nmod tests {\n    use super::*;\n");
        for f in &module.functions {
            for (idx, ex) in f.examples.iter().enumerate() {
                let Some(args) = self.args_const(f, ex) else {
                    continue;
                };
                let Some(exp) = rust_const(&ex.expected, &f.ret, self.profile) else {
                    continue;
                };
                if is_gb {
                    out.push_str(&format!(
                        "    #[test]\n    fn test_{}_{}( ) {{\n        assert_eq!({}({}), Ok({}));\n    }}\n",
                        f.name,
                        idx + 1,
                        f.name,
                        args.join(", "),
                        exp
                    ));
                } else {
                    let all = args;
                    out.push_str(&format!(
                        "    #[test]\n    fn test_{}_{}( ) {{\n        let mut fuel: u64 = 100_000;\n        assert_eq!({}({}, &mut fuel), {});\n    }}\n",
                        f.name,
                        idx + 1,
                        f.name,
                        all.join(", "),
                        exp
                    ));
                }
            }
        }
        out.push_str("}\n");
        out
    }

    pub fn generate(&mut self, module: &VModule) -> String {
        let mut out = String::new();
        if self.profile.is_sw_gb() {
            out.push_str("#![no_std]\n#![forbid(unsafe_code)]\n");
        } else {
            out.push_str("#![forbid(unsafe_code)]\n");
        }
        out.push_str("#![allow(dead_code, unused_variables, unused_parens, non_snake_case, unreachable_code, unused_comparisons)]\n");
        if self.profile.is_sw_gb() {
            out.push_str("#[cfg(test)]\n#[allow(unused_extern_crates)]\nextern crate std;\n");
            out.push_str(RUNTIME_BASE);
            out.push_str(RUNTIME_CAST);
        } else {
            out.push_str(RUNTIME_BASE);
            out.push_str(RUNTIME_CAST);
            out.push_str(RUNTIME_STD);
        }
        for f in &module.functions {
            out.push_str(&self.emit_function(f));
        }
        out.push_str(&self.emit_tests(module));
        out
    }
}

pub fn generate(profile: Profile, module: &VModule) -> String {
    RustGen::new(profile).generate(module)
}
