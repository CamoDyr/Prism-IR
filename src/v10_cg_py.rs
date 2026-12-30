//! Python code generation for the v10 profile.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::cg::pyrt::PY_RUNTIME;
use crate::v10::cg::util::py_const;

#[path = "v10_cg_pyexpr.rs"]
mod pyexpr;

pub struct PyGen {
    pub(crate) counter: usize,
}

impl Default for PyGen {
    fn default() -> Self {
        Self::new()
    }
}

impl PyGen {
    pub fn new() -> Self {
        Self { counter: 0 }
    }

    pub(crate) fn fresh(&mut self, base: &str) -> String {
        self.counter += 1;
        format!("v_{}_{}", base, self.counter)
    }

    fn emit_stmt(
        &mut self,
        e: &VExpr,
        target: &str,
        env: &HashMap<String, String>,
        level: usize,
        out: &mut String,
    ) {
        let ind = "    ".repeat(level);
        match &e.kind {
            VExprKind::Let(binds, body) => {
                let mut cur = env.clone();
                for b in binds {
                    let var = self.fresh(&b.name);
                    let init = self.expr(&b.init, &cur);
                    out.push_str(&format!("{}{} = {}\n", ind, var, init));
                    cur.insert(b.name.clone(), var);
                }
                self.emit_stmt(body, target, &cur, level, out);
            }
            VExprKind::If(c, t, el) => {
                let cond = self.expr(c, env);
                out.push_str(&format!("{}if {}:\n", ind, cond));
                self.emit_stmt(t, target, env, level + 1, out);
                out.push_str(&format!("{}else:\n", ind));
                self.emit_stmt(el, target, env, level + 1, out);
            }
            VExprKind::Ret(inner) => {
                let code = self.expr(inner, env);
                out.push_str(&format!("{}return {}\n", ind, code));
            }
            _ => {
                let code = self.expr(e, env);
                out.push_str(&format!("{}{} = {}\n", ind, target, code));
            }
        }
    }

    fn function(&mut self, f: &VFunc) -> String {
        let mut env = HashMap::new();
        let mut params = Vec::new();
        for p in &f.params {
            let n = format!("p_{}", p.name);
            env.insert(p.name.clone(), n.clone());
            params.push(n);
        }
        params.push("fuel".into());
        let pre = if f.pres.is_empty() {
            "True".into()
        } else {
            f.pres
                .iter()
                .map(|c| format!("({})", self.expr(&c.expr, &env)))
                .collect::<Vec<_>>()
                .join(" and ")
        };
        let mut post_env = env.clone();
        post_env.insert("result".into(), "result".into());
        let post = if f.posts.is_empty() {
            "True".into()
        } else {
            f.posts
                .iter()
                .map(|c| format!("({})", self.expr(&c.expr, &post_env)))
                .collect::<Vec<_>>()
                .join(" and ")
        };
        let mut body = String::new();
        self.emit_stmt(&f.body, "__value", &env, 3, &mut body);
        format!(
            "\ndef {}({}):\n    with _PrismCallGuard():\n        _prism_fuel_charge(fuel, 'fn {}')\n        if not ({}):\n            raise RuntimeError('Prism-IR precondition failed')\n        def __body():\n            __value = None\n{}            return __value\n        result = __body()\n        if not ({}):\n            raise RuntimeError('Prism-IR postcondition failed')\n        return result\n",
            f.name,
            params.join(", "),
            f.name,
            pre,
            body,
            post
        )
    }

    fn tests(&mut self, module: &VModule) -> String {
        let mut out = String::from("\n\nclass TestPrism(unittest.TestCase):\n");
        for f in &module.functions {
            for (i, ex) in f.examples.iter().enumerate() {
                let mut args = Vec::new();
                for p in &f.params {
                    if let Some((_, val)) = ex.args.iter().find(|(n, _)| n == &p.name) {
                        if let Some(c) = py_const(val, &p.ty) {
                            args.push(c);
                        }
                    }
                }
                let Some(exp) = py_const(&ex.expected, &f.ret) else {
                    continue;
                };
                let call = if args.is_empty() {
                    format!("{}(fuel)", f.name)
                } else {
                    format!("{}({}, fuel)", f.name, args.join(", "))
                };
                out.push_str(&format!(
                    "    def test_{}_{}(self):\n        fuel = [100_000]\n        self.assertEqual({}, {})\n",
                    f.name,
                    i + 1,
                    call,
                    exp
                ));
            }
        }
        out.push_str("\n\nif __name__ == '__main__':\n    unittest.main(verbosity=2)\n");
        out
    }

    pub fn generate(&mut self, module: &VModule) -> String {
        let mut out = String::from("# Generated by Prism-IR v1.0 (profile v10)\nimport unittest\n");
        out.push_str(PY_RUNTIME);
        for f in &module.functions {
            out.push_str(&self.function(f));
        }
        out.push_str(&self.tests(module));
        out
    }
}

pub fn generate(module: &VModule) -> String {
    PyGen::new().generate(module)
}
