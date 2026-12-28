//! Static I/O taint analysis for v0.6: data returned by `read-file` is untrusted external
//! input and may never flow (directly, via `let`, or across calls) into a file path argument.

use std::collections::HashMap;

use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::lel::Program;

struct FnInfo<'a> {
    module: usize,
    func: &'a Func,
}

#[derive(Clone, PartialEq, Eq)]
struct TaintState {
    ret: Vec<bool>,
    params: Vec<Vec<bool>>,
}

struct Pass<'a> {
    module_calls: &'a [HashMap<String, usize>],
    state: &'a TaintState,
    updates: Option<&'a mut Vec<Vec<bool>>>,
    sinks: Option<&'a mut Vec<Diagnostic>>,
    func_name: &'a str,
    implicit: bool,
}

impl<'a> Pass<'a> {
    fn sink(&mut self, form: &str, arg: &Expr, module: usize) {
        if let Some(sinks) = self.sinks.as_deref_mut() {
            let _ = module;
            sinks.push(Diagnostic::new(
                "E_TAINT_PATH",
                &arg.node(),
                arg.line,
                arg.col,
                format!(
                    "Tainted external I/O data flows into the '{}' path argument in function '{}'",
                    form, self.func_name
                ),
                "Never use data returned by read-file as a file path; pass a literal or validated static path.",
            ));
        }
    }

    fn implicit_sink(&mut self, form: &str, expr: &Expr) {
        if let Some(sinks) = self.sinks.as_deref_mut() {
            sinks.push(Diagnostic::new(
                "E_TAINT_IMPLICIT",
                &expr.node(),
                expr.line,
                expr.col,
                format!(
                    "Implicit flow: '{}' is inside an if branch whose condition depends on tainted read-file data in function '{}'",
                    form, self.func_name
                ),
                "Do not place write-file/append-file in an if branch controlled by read-file data; branch on trusted values or validate external data first.",
            ));
        }
    }

    fn analyze_call(&mut self, c: &CallExpr, env: &HashMap<String, bool>, module: usize) -> bool {
        let mut arg_taints = Vec::with_capacity(c.args.len());
        for arg in &c.args {
            arg_taints.push(self.taint(arg, env, module));
        }
        let Some(&callee) = self.module_calls[module].get(&c.name) else {
            return false;
        };
        if let Some(updates) = self.updates.as_deref_mut() {
            for (i, tainted) in arg_taints.into_iter().enumerate() {
                if tainted && i < updates[callee].len() {
                    updates[callee][i] = true;
                }
            }
        }
        self.state.ret[callee]
    }

    fn taint(&mut self, e: &Expr, env: &HashMap<String, bool>, module: usize) -> bool {
        match &e.kind {
            ExprKind::Lit(_) => false,
            ExprKind::Ident(name) => env.get(name).copied().unwrap_or(false),
            ExprKind::Let(bs, body) => {
                let mut local = env.clone();
                for b in bs {
                    let tainted = self.taint(&b.init, &local, module);
                    local.insert(b.name.clone(), tainted);
                }
                self.taint(body, &local, module)
            }
            ExprKind::If(cond, then_e, else_e) => {
                let cond_tainted = self.taint(cond, env, module);
                let old_implicit = self.implicit;
                if cond_tainted {
                    self.implicit = true;
                }
                let t_true = self.taint(then_e, env, module);
                let t_false = self.taint(else_e, env, module);
                self.implicit = old_implicit;
                cond_tainted || t_true || t_false
            }
            ExprKind::Binary(_, l, r) => {
                let tl = self.taint(l, env, module);
                let tr = self.taint(r, env, module);
                tl || tr
            }
            ExprKind::Not(x) | ExprKind::ToF64(x) | ExprKind::Ret(x) => self.taint(x, env, module),
            ExprKind::ReadFile(path) => {
                if self.taint(path, env, module) {
                    self.sink("read-file", path, module);
                }
                true
            }
            ExprKind::FileExists(path) => {
                if self.taint(path, env, module) {
                    self.sink("file-exists", path, module);
                }
                false
            }
            ExprKind::WriteFile(path, content) => {
                if self.implicit {
                    self.implicit_sink("write-file", e);
                }
                if self.taint(path, env, module) {
                    self.sink("write-file", path, module);
                }
                self.taint(content, env, module);
                false
            }
            ExprKind::AppendFile(path, content) => {
                if self.implicit {
                    self.implicit_sink("append-file", e);
                }
                if self.taint(path, env, module) {
                    self.sink("append-file", path, module);
                }
                self.taint(content, env, module);
                false
            }
            ExprKind::Call(c) => self.analyze_call(c, env, module),
            ExprKind::Loop(l) => {
                self.taint(&l.start, env, module);
                self.taint(&l.end, env, module);
                let init_taint = self.taint(&l.init, env, module);
                let mut local = env.clone();
                local.insert(l.index.clone(), false);
                local.insert(l.acc.clone(), init_taint);
                let step_taint = self.taint(&l.step, &local, module);
                init_taint || step_taint
            }
        }
    }
}

fn build_indexes<'a>(program: &'a Program) -> (Vec<FnInfo<'a>>, Vec<HashMap<String, usize>>) {
    let mut modules: Vec<&Module> = vec![&program.main];
    for l in &program.libs {
        modules.push(&l.module);
    }
    let mut by_module_name: HashMap<(usize, String), usize> = HashMap::new();
    let mut infos = Vec::new();
    for (mi, m) in modules.iter().enumerate() {
        for f in &m.functions {
            let gid = infos.len();
            by_module_name.insert((mi, f.name.clone()), gid);
            infos.push(FnInfo {
                module: mi,
                func: f,
            });
        }
    }
    let lib_module: HashMap<&str, usize> = program
        .libs
        .iter()
        .enumerate()
        .map(|(i, l)| (l.name.as_str(), i + 1))
        .collect();
    let mut module_calls = Vec::with_capacity(modules.len());
    for (mi, m) in modules.iter().enumerate() {
        let mut map = HashMap::new();
        for f in &m.functions {
            if let Some(&gid) = by_module_name.get(&(mi, f.name.clone())) {
                map.insert(f.name.clone(), gid);
            }
        }
        for imp in &m.imports {
            if let Some(&target_mod) = lib_module.get(imp.lib.as_str()) {
                if let Some(&gid) = by_module_name.get(&(target_mod, imp.name.clone())) {
                    map.insert(imp.alias.clone(), gid);
                }
            }
        }
        module_calls.push(map);
    }
    (infos, module_calls)
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let (infos, module_calls) = build_indexes(program);
    let mut state = TaintState {
        ret: vec![false; infos.len()],
        params: infos
            .iter()
            .map(|info| vec![false; info.func.params.len()])
            .collect(),
    };
    loop {
        let mut next_params = state.params.clone();
        let mut next_ret = state.ret.clone();
        for (gid, info) in infos.iter().enumerate() {
            let env: HashMap<String, bool> = info
                .func
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name.clone(), state.params[gid][i]))
                .collect();
            let mut pass = Pass {
                module_calls: &module_calls,
                state: &state,
                updates: Some(&mut next_params),
                sinks: None,
                func_name: &info.func.name,
                implicit: false,
            };
            let tainted = pass.taint(&info.func.body, &env, info.module);
            if tainted {
                next_ret[gid] = true;
            }
        }
        if next_ret == state.ret && next_params == state.params {
            break;
        }
        state = TaintState {
            ret: next_ret,
            params: next_params,
        };
    }
    let mut diags = Vec::new();
    for (gid, info) in infos.iter().enumerate() {
        let env: HashMap<String, bool> = info
            .func
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), state.params[gid][i]))
            .collect();
        let mut pass = Pass {
            module_calls: &module_calls,
            state: &state,
            updates: None,
            sinks: Some(&mut diags),
            func_name: &info.func.name,
            implicit: false,
        };
        pass.taint(&info.func.body, &env, info.module);
    }
    diags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn compile_codes(src: &str) -> Vec<String> {
        let r = lex(src);
        let (mut m, _) = parse(&r.tokens);
        let _ = crate::types::check(&mut m);
        let prog = Program {
            main: m,
            libs: Vec::new(),
        };
        check(&prog).into_iter().map(|d| d.code).collect()
    }

    #[test]
    fn flags_read_file_taint_in_paths_and_allows_content() {
        let bad = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file (read-file "notes/out.txt") "x"))"#;
        assert_eq!(compile_codes(bad), vec!["E_TAINT_PATH"]);
        let ok = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" (read-file "notes/in.txt")))"#;
        assert!(compile_codes(ok).is_empty());
        let implicit = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (== (read-file "notes/in.txt") "go") (write-file "notes/a.txt" "x") (append-file "notes/b.txt" "y")))"#;
        let codes = compile_codes(implicit);
        assert!(codes.iter().any(|c| c == "E_TAINT_IMPLICIT"), "{:?}", codes);
    }
}
