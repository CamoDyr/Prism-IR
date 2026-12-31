//! Python code generation for the v10 profile.

use std::collections::{HashMap, HashSet};

use crate::v10::ast::*;
use crate::v10::cg::ident::ident_part;
use crate::v10::cg::pyrt::PY_RUNTIME;
use crate::v10::cg::util::py_const;

#[path = "v10_cg_pyexpr.rs"]
mod pyexpr;

fn py_reserved(name: &str) -> bool {
    matches!(
        name,
        "False"
            | "None"
            | "True"
            | "and"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "del"
            | "elif"
            | "else"
            | "except"
            | "finally"
            | "for"
            | "from"
            | "global"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "nonlocal"
            | "not"
            | "or"
            | "pass"
            | "raise"
            | "return"
            | "try"
            | "while"
            | "with"
            | "yield"
            | "match"
            | "case"
    )
}

fn py_ident(name: &str) -> String {
    let mut chars = name.bytes();
    let plain = matches!(chars.next(), Some(b) if b.is_ascii_alphabetic() || b == b'_')
        && chars.all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if plain && !py_reserved(name) {
        name.to_string()
    } else {
        let hex: String = name.bytes().map(|b| format!("{:02x}", b)).collect();
        format!("prism_fn_{}", hex)
    }
}

pub struct PyGen {
    pub(crate) counter: usize,
    pub(crate) names: HashMap<String, String>,
}

impl Default for PyGen {
    fn default() -> Self {
        Self::new()
    }
}

impl PyGen {
    pub fn new() -> Self {
        Self {
            counter: 0,
            names: HashMap::new(),
        }
    }

    pub(crate) fn fresh(&mut self, base: &str) -> String {
        self.counter += 1;
        format!("v_{}_{}", ident_part(base), self.counter)
    }

    pub(crate) fn py_name(&self, name: &str) -> String {
        self.names
            .get(name)
            .cloned()
            .unwrap_or_else(|| py_ident(name))
    }

    fn build_names(&mut self, module: &VModule) {
        let mut used: HashSet<String> = HashSet::new();
        for f in &module.functions {
            let mut cand = py_ident(&f.name);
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
            self.names.insert(f.name.clone(), cand);
        }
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
            let n = format!("p_{}", ident_part(&p.name));
            env.insert(p.name.clone(), n.clone());
            params.push(n);
        }
        params.push("fuel".into());
        let fname = self.py_name(&f.name);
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
            fname,
            params.join(", "),
            fname,
            pre,
            body,
            post
        )
    }

    fn tests(&mut self, module: &VModule) -> String {
        let mut out = String::from("\n\nclass TestPrism(unittest.TestCase):\n");
        for f in &module.functions {
            let fname = self.py_name(&f.name);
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
                    format!("{}(fuel)", fname)
                } else {
                    format!("{}({}, fuel)", fname, args.join(", "))
                };
                out.push_str(&format!(
                    "    def test_{}_{}(self):\n        fuel = [100_000]\n        self.assertEqual({}, {})\n",
                    fname,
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
        self.build_names(module);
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
