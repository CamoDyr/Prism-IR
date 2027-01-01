//! Rust code generation for v10 (std) and sw-gb (no_std, Result ABI).
use std::collections::{HashMap, HashSet};

use crate::codegen_fs::generate_helpers_public;
use crate::v10::ast::*;
use crate::v10::profile::Profile;

use crate::v10::cg::ident::{ident_part, rust_public_ident};
use crate::v10::cg::runtime::RUNTIME_BASE;
use crate::v10::cg::runtime_cast::RUNTIME_CAST;
use crate::v10::cg::runtime_std::RUNTIME_STD;
use crate::v10::cg::util::{rust_const, rust_ty};
pub(crate) const V10_DEFAULT_FUEL: u64 = 100_010;

pub struct RustGen {
    pub(crate) profile: Profile,
    pub(crate) counter: usize,
    pub(crate) public_names: HashMap<String, String>,
    pub(crate) fuel_names: HashMap<String, String>,
}

impl RustGen {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            counter: 0,
            public_names: HashMap::new(),
            fuel_names: HashMap::new(),
        }
    }

    pub(crate) fn fresh(&mut self, base: &str) -> String {
        self.counter += 1;
        format!("__{}_{}", ident_part(base), self.counter)
    }

    pub(crate) fn public_name(&self, name: &str) -> String {
        self.public_names
            .get(name)
            .cloned()
            .unwrap_or_else(|| rust_public_ident(name))
    }

    pub(crate) fn with_fuel_name(&self, name: &str) -> String {
        self.fuel_names
            .get(name)
            .cloned()
            .unwrap_or_else(|| format!("{}_with_fuel", rust_public_ident(name)))
    }

    fn build_names(&mut self, module: &VModule) {
        let mut used: HashSet<String> = crate::v10::cg::ident::runtime_names();
        for f in &module.functions {
            let mut cand = rust_public_ident(&f.name);
            if used.contains(&cand) {
                let mut i = 1usize;
                loop {
                    let alt = format!("{}__{}", cand, i);
                    if used.insert(alt.clone()) {
                        cand = alt;
                        break;
                    }
                    i += 1;
                }
            } else {
                used.insert(cand.clone());
            }
            self.public_names.insert(f.name.clone(), cand);
        }
        let mut internal_used: HashSet<String> = HashSet::new();
        for f in &module.functions {
            let base = self
                .public_names
                .get(&f.name)
                .cloned()
                .unwrap_or_else(|| rust_public_ident(&f.name));
            let mut cand = format!("{}_with_fuel", base);
            if used.contains(&cand) || internal_used.contains(&cand) {
                let mut i = 1usize;
                loop {
                    let alt = format!("prism_internal_{}_{}_with_fuel", base, i);
                    if !used.contains(&alt) && internal_used.insert(alt.clone()) {
                        cand = alt;
                        break;
                    }
                    i += 1;
                }
            } else {
                internal_used.insert(cand.clone());
            }
            self.fuel_names.insert(f.name.clone(), cand);
        }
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
        let mut param_names = Vec::new();
        for p in &f.params {
            let name = format!("p_{}", ident_part(&p.name));
            env.insert(p.name.clone(), name.clone());
            params.push(format!("{}: {}", name, rust_ty(&p.ty, self.profile)));
            param_names.push(name);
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
        let public = self.public_name(&f.name);
        let mut sig_params = params.clone();
        sig_params.push("fuel: &mut u64".into());
        sig_params.push("depth: u32".into());
        let mut out = String::new();
        if is_gb {
            let call_args = {
                let mut v = param_names.clone();
                v.push("&mut fuel".into());
                v.push("0".into());
                v.join(", ")
            };
            out.push_str(&format!(
                "pub fn {}({}) -> Result<{}, PrismError> {{\n",
                public,
                params.join(", "),
                ret_ty
            ));
            out.push_str(&format!("    let mut fuel: u64 = {};\n", V10_DEFAULT_FUEL));
            out.push_str(&format!("    {}({})\n}}\n", with_fuel, call_args));
        } else {
            let mut sig = params.clone();
            sig.push("fuel: &mut u64".into());
            out.push_str(&format!(
                "pub fn {}({}) -> {} {{\n",
                public,
                sig.join(", "),
                ret_ty
            ));
            let call = if param_names.is_empty() {
                format!("{}(fuel, 0)", with_fuel)
            } else {
                format!("{}({}, fuel, 0)", with_fuel, param_names.join(", "))
            };
            out.push_str(&format!(
                "    match {} {{\n        Ok(v) => v,\n        Err(e) => prism_panic(e),\n    }}\n}}\n",
                call
            ));
        }
        out.push_str(&format!(
            "pub fn {}({}) -> Result<{}, PrismError> {{\n",
            with_fuel,
            sig_params.join(", "),
            ret_ty
        ));
        out.push_str(
            "    if depth >= 64 {\n        return Err(PrismError::DepthExceeded);\n    }\n",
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
        let mut body = String::new();
        for f in &module.functions {
            let public = self.public_name(&f.name);
            for (idx, ex) in f.examples.iter().enumerate() {
                let Some(args) = self.args_const(f, ex) else {
                    panic!(
                        "internal error: checked example {} of '{}' has a non-literal argument",
                        idx + 1,
                        f.name
                    );
                };
                let Some(exp) = rust_const(&ex.expected, &f.ret, self.profile) else {
                    panic!(
                        "internal error: checked example {} of '{}' has a non-literal expected value",
                        idx + 1,
                        f.name
                    );
                };
                if is_gb {
                    let assertion = if f.ret == Ty::F64 {
                        format!(
                            "assert!(matches!({}({}), Ok(v) if (v - {}).abs() < 1e-9));",
                            public,
                            args.join(", "),
                            exp
                        )
                    } else {
                        format!("assert_eq!({}({}), Ok({}));", public, args.join(", "), exp)
                    };
                    body.push_str(&format!(
                        "    #[test]\n    fn test_{}_{}( ) {{\n        {}\n    }}\n",
                        public,
                        idx + 1,
                        assertion
                    ));
                } else {
                    let call = if args.is_empty() {
                        format!("{}(&mut __prism_test_fuel)", public)
                    } else {
                        format!("{}({}, &mut __prism_test_fuel)", public, args.join(", "))
                    };
                    let assertion = if f.ret == Ty::F64 {
                        format!("assert!(({} - {}).abs() < 1e-9);", call, exp)
                    } else {
                        format!("assert_eq!({}, {});", call, exp)
                    };
                    body.push_str(&format!(
                        "    #[test]\n    fn test_{}_{}( ) {{\n        let mut __prism_test_fuel: u64 = {};\n        {}\n    }}\n",
                        public,
                        idx + 1,
                        V10_DEFAULT_FUEL,
                        assertion
                    ));
                }
            }
        }
        if body.is_empty() {
            return String::new();
        }
        format!(
            "\n#[cfg(test)]\nmod tests {{\n    use super::*;\n{}}}\n",
            body
        )
    }

    pub fn generate(&mut self, module: &VModule) -> String {
        self.build_names(module);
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
            let usage = crate::v10::cg::fs_usage::module_fs_usage(module);
            out.push_str(&generate_helpers_public(usage));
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
