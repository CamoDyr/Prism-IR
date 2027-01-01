//! Deterministic Python 3 backend for Prism-IR v0.6.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::codegen_py_fs_runtime::PY_FS_RUNTIME;
use crate::codegen_py_runtime::PY_RUNTIME;
use crate::codegen_python_util::{ind, py_literal, py_reserved, py_string_literal, py_var};
use crate::lel::Program;

#[path = "codegen_python_expr.rs"]
mod expr;

pub(crate) struct PyGen {
    pub(crate) maps: HashMap<String, HashMap<String, String>>,
    pub(crate) current_module: String,
    pub(crate) temp: usize,
}

fn module_key(is_lib: bool, name: &str) -> String {
    if is_lib {
        format!("lib:{}", name)
    } else {
        "main".to_string()
    }
}

fn alloc_name(candidate: &str, used: &mut HashSet<String>) -> String {
    let mut name = candidate.to_string();
    let mut n = 2usize;
    while !used.insert(name.clone()) {
        name = format!("{}_{}", candidate, n);
        n += 1;
    }
    name
}

impl PyGen {
    fn new(program: &Program) -> Self {
        let mut maps: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut used: HashSet<String> = HashSet::new();
        for lib in &program.libs {
            let key = module_key(true, &lib.name);
            let mut m = HashMap::new();
            for f in &lib.module.functions {
                let base = format!("mod_{}__{}", lib.name, f.name);
                m.insert(f.name.clone(), alloc_name(&base, &mut used));
            }
            maps.insert(key, m);
        }
        let mut main_map = HashMap::new();
        for f in &program.main.functions {
            let base = if py_reserved(&f.name) {
                format!("prism_fn_{}", f.name)
            } else {
                f.name.clone()
            };
            main_map.insert(f.name.clone(), alloc_name(&base, &mut used));
        }
        maps.insert("main".to_string(), main_map);
        PyGen {
            maps,
            current_module: "main".to_string(),
            temp: 0,
        }
    }

    fn py_name(&self, module_key: &str, fn_name: &str) -> String {
        self.maps
            .get(module_key)
            .and_then(|m| m.get(fn_name))
            .cloned()
            .unwrap_or_else(|| fn_name.to_string())
    }

    pub(crate) fn call_target(&self, name: &str) -> String {
        if let Some(rest) = name.strip_prefix("crate::") {
            if let Some((lib, fn_name)) = rest.split_once("::") {
                let key = module_key(true, lib);
                return self.py_name(&key, fn_name);
            }
        }
        self.py_name(&self.current_module, name)
    }

    fn emit_module(&mut self, name: &str, is_lib: bool, module: &Module, out: &mut String) {
        let key = module_key(is_lib, name);
        self.current_module = key.clone();
        for f in &module.functions {
            self.temp = 0;
            let py_name = self.py_name(&key, &f.name);
            self.emit_function(f, &py_name, out);
        }
    }

    fn emit_function(&mut self, f: &Func, py_name: &str, out: &mut String) {
        let mut env: HashMap<String, String> = HashMap::new();
        let mut params: Vec<String> = Vec::new();
        for p in &f.params {
            let pv = py_var(&p.name);
            env.insert(p.name.clone(), pv.clone());
            params.push(pv);
        }
        let sig = if params.is_empty() {
            "fuel: list[int]".to_string()
        } else {
            format!("{}, fuel: list[int]", params.join(", "))
        };
        out.push_str(&format!("\ndef {}({}):\n", py_name, sig));
        out.push_str(&format!("{}with _PrismCallGuard():\n", ind(1)));
        out.push_str(&format!(
            "{}_prism_fuel_charge(fuel, {})\n",
            ind(2),
            py_string_literal(&format!("fn {}", f.name))
        ));
        for c in &f.pres {
            let cond = self.fresh("cond");
            self.emit_value(&c.expr, &cond, 2, &env, out);
            let msg = format!("Precondition failed: {}", c.expr.canon);
            out.push_str(&format!(
                "{}if not {}:\n{}    raise RuntimeError({})\n",
                ind(2),
                cond,
                ind(2),
                py_string_literal(&msg)
            ));
        }
        out.push_str(&format!("{}def __prism_body():\n", ind(2)));
        let body_env = env.clone();
        self.emit_value(&f.body, "__prism_result", 3, &body_env, out);
        out.push_str(&format!("{}return __prism_result\n", ind(3)));
        out.push_str(&format!("{}result = __prism_body()\n", ind(2)));
        let mut post_env = env;
        post_env.insert("result".to_string(), "result".to_string());
        for c in &f.posts {
            let cond = self.fresh("cond");
            self.emit_value(&c.expr, &cond, 2, &post_env, out);
            let msg = format!("Postcondition failed: {}", c.expr.canon);
            out.push_str(&format!(
                "{}if not {}:\n{}    raise RuntimeError({})\n",
                ind(2),
                cond,
                ind(2),
                py_string_literal(&msg)
            ));
        }
        out.push_str(&format!("{}return result\n", ind(2)));
    }

    fn emit_test_class(&mut self, program: &Program, out: &mut String) {
        out.push_str("\nclass _PrismExamplesTest(unittest.TestCase):\n");
        let mut used_methods: HashSet<String> = HashSet::new();
        let mut emitted = false;
        let mut targets: Vec<(String, &Module, bool, String)> = Vec::new();
        for lib in &program.libs {
            let key = module_key(true, &lib.name);
            targets.push((lib.name.clone(), &lib.module, true, key));
        }
        targets.push(("main".to_string(), &program.main, false, "main".to_string()));
        for (_name, module, _is_lib, key) in targets {
            for f in &module.functions {
                let py_name = self.py_name(&key, &f.name);
                let base = format!("test_{}_examples", py_name);
                let method = alloc_name(&base, &mut used_methods);
                out.push_str(&format!("    def {}(self):\n", method));
                if f.examples.is_empty() {
                    out.push_str("        pass\n");
                    continue;
                }
                emitted = true;
                for (idx, ex) in f.examples.iter().enumerate() {
                    let args: Vec<String> = ex
                        .args
                        .iter()
                        .zip(f.params.iter())
                        .map(|((_, lit), param)| py_literal(lit, param.ty))
                        .collect();
                    let call = if args.is_empty() {
                        format!("{}(fuel)", py_name)
                    } else {
                        format!("{}({}, fuel)", py_name, args.join(", "))
                    };
                    let expected = py_literal(&ex.expected, f.ret);
                    out.push_str("        fuel = [100_000]\n");
                    if f.ret == Type::F64 {
                        out.push_str(&format!(
                            "        self.assertLess(abs({} - {}), 1e-9, \"example {}\")\n",
                            call,
                            expected,
                            idx + 1
                        ));
                    } else {
                        out.push_str(&format!(
                            "        self.assertEqual({}, {}, \"example {}\")\n",
                            call,
                            expected,
                            idx + 1
                        ));
                    }
                }
            }
        }
        if !emitted {
            out.push_str("    pass\n");
        }
        out.push_str("\n\nif __name__ == \"__main__\":\n    unittest.main(verbosity=2)\n");
    }
}

pub(crate) fn generate_program(program: &Program) -> String {
    let mut gen = PyGen::new(program);
    let mut out = String::from(PY_RUNTIME);
    out.push_str(PY_FS_RUNTIME);
    for lib in &program.libs {
        gen.emit_module(&lib.name, true, &lib.module, &mut out);
    }
    gen.emit_module("main", false, &program.main, &mut out);
    gen.emit_test_class(program, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    #[test]
    fn emits_basic_python_module() {
        let src = "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 1) x)";
        let r = lex(src);
        let (mut m, d) = parse(&r.tokens);
        assert!(d.is_empty());
        assert!(crate::types::check(&mut m).is_empty());
        let prog = Program {
            main: m,
            libs: Vec::new(),
        };
        let py = generate_program(&prog);
        assert!(py.contains("def f(p_x, fuel: list[int]):"));
        assert!(py.contains("class _PrismCallGuard"));
        assert!(py.contains("fuel = [100_000]"));
        assert!(py.contains("test_f_examples"));
    }
}
