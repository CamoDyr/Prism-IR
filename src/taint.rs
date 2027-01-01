//! Static I/O taint analysis: external filesystem data may never flow into a
//! file path, and effectful writes may never be controlled by such data.
//! Each expression yields `(taint, escape)`: escape means a tainted early
//! return may skip later sequenced operands, so those operands run under
//! implicit tainted control.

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
    writes: Vec<bool>,
}

struct Pass<'a> {
    module_calls: &'a [HashMap<String, usize>],
    state: &'a TaintState,
    updates: Option<&'a mut Vec<Vec<bool>>>,
    sinks: Option<&'a mut Vec<Diagnostic>>,
    func_name: &'a str,
    direct_write: bool,
}

impl<'a> Pass<'a> {
    fn sink(&mut self, form: &str, arg: &Expr) {
        if let Some(sinks) = self.sinks.as_deref_mut() {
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
                    "Implicit flow: '{}' execution is controlled by tainted external I/O data in function '{}'",
                    form, self.func_name
                ),
                "Do not place writes or writer calls under control of read-file data; branch on trusted values.",
            ));
        }
    }

    fn analyze_call(
        &mut self,
        e: &Expr,
        c: &CallExpr,
        env: &HashMap<String, bool>,
        module: usize,
        cond: bool,
    ) -> (bool, bool) {
        let mut arg_taints = Vec::with_capacity(c.args.len());
        let mut escape = false;
        for arg in &c.args {
            let (t, e2) = self.taint(arg, env, module, cond || escape);
            arg_taints.push(t);
            escape |= e2;
        }
        let Some(&callee) = self.module_calls[module].get(&c.name) else {
            return (escape, escape);
        };
        if self.state.writes[callee] {
            self.direct_write = true;
            if cond || escape {
                self.implicit_sink(&c.name, e);
            }
        }
        if let Some(updates) = self.updates.as_deref_mut() {
            for (i, tainted) in arg_taints.into_iter().enumerate() {
                if tainted && i < updates[callee].len() {
                    updates[callee][i] = true;
                }
            }
        }
        (self.state.ret[callee] || escape, escape)
    }

    fn taint(
        &mut self,
        e: &Expr,
        env: &HashMap<String, bool>,
        module: usize,
        cond: bool,
    ) -> (bool, bool) {
        match &e.kind {
            ExprKind::Lit(_) => (false, false),
            ExprKind::Ident(name) => (env.get(name).copied().unwrap_or(false), false),
            ExprKind::Let(bs, body) => {
                let mut local = env.clone();
                let mut escape = false;
                for b in bs {
                    let (t, e2) = self.taint(&b.init, &local, module, cond || escape);
                    local.insert(b.name.clone(), t);
                    escape |= e2;
                }
                let (bt, be) = self.taint(body, &local, module, cond || escape);
                (bt || escape, escape || be)
            }
            ExprKind::If(c, then_e, else_e) => {
                let (ct, ce) = self.taint(c, env, module, cond);
                let branch = cond || ct || ce;
                let (tt, te) = self.taint(then_e, env, module, branch);
                let (et, ee) = self.taint(else_e, env, module, branch);
                (ct || tt || et || ce || te || ee, ce || te || ee)
            }
            ExprKind::Binary(op, l, r) => {
                let (lt, le) = self.taint(l, env, module, cond);
                let short = matches!(*op, BinOp::And | BinOp::Or);
                let right = cond || le || (short && lt);
                let (rt, re) = self.taint(r, env, module, right);
                (lt || rt || le || re, le || re)
            }
            ExprKind::Not(x) | ExprKind::ToF64(x) => {
                let (t, e2) = self.taint(x, env, module, cond);
                (t || e2, e2)
            }
            ExprKind::Ret(x) => {
                let (t, e2) = self.taint(x, env, module, cond);
                (t || cond || e2, cond || e2)
            }
            ExprKind::ReadFile(path) => {
                let (pt, pe) = self.taint(path, env, module, cond);
                if pt {
                    self.sink("read-file", path);
                }
                (true, pe)
            }
            ExprKind::FileExists(path) => {
                let (pt, pe) = self.taint(path, env, module, cond);
                if pt {
                    self.sink("file-exists", path);
                }
                (true, pe)
            }
            ExprKind::WriteFile(path, content) | ExprKind::AppendFile(path, content) => {
                self.direct_write = true;
                let (pt, pe) = self.taint(path, env, module, cond);
                let (_, ce) = self.taint(content, env, module, cond || pe);
                if cond || pe || ce {
                    self.implicit_sink("write-file", e);
                }
                if pt {
                    self.sink("write-file", path);
                }
                (true, pe || ce)
            }
            ExprKind::Call(c) => self.analyze_call(e, c, env, module, cond),
            ExprKind::Loop(l) => {
                let (st, se) = self.taint(&l.start, env, module, cond);
                let (en, ee) = self.taint(&l.end, env, module, cond || se);
                let (init, ie) = self.taint(&l.init, env, module, cond || se || ee);
                let mut local = env.clone();
                local.insert(l.index.clone(), st || en);
                local.insert(l.acc.clone(), init || se || ee);
                let step_cond = cond || st || en || init || se || ee || ie;
                let (step, spe) = self.taint(&l.step, &local, module, step_cond);
                let esc = se || ee || ie || spe;
                (init || st || en || step || esc, esc)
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

fn env_for(info: &FnInfo, params: &[bool]) -> HashMap<String, bool> {
    info.func
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), params[i]))
        .collect()
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let (infos, module_calls) = build_indexes(program);
    let mut state = TaintState {
        ret: vec![false; infos.len()],
        params: infos
            .iter()
            .map(|info| vec![false; info.func.params.len()])
            .collect(),
        writes: vec![false; infos.len()],
    };
    loop {
        let mut next = state.clone();
        for (gid, info) in infos.iter().enumerate() {
            let env = env_for(info, &state.params[gid]);
            let mut pass = Pass {
                module_calls: &module_calls,
                state: &state,
                updates: Some(&mut next.params),
                sinks: None,
                func_name: &info.func.name,
                direct_write: false,
            };
            let (tainted, _) = pass.taint(&info.func.body, &env, info.module, false);
            if tainted {
                next.ret[gid] = true;
            }
            if pass.direct_write {
                next.writes[gid] = true;
            }
        }
        if next == state {
            break;
        }
        state = next;
    }
    let mut diags = Vec::new();
    for (gid, info) in infos.iter().enumerate() {
        let env = env_for(info, &state.params[gid]);
        let mut pass = Pass {
            module_calls: &module_calls,
            state: &state,
            updates: None,
            sinks: Some(&mut diags),
            func_name: &info.func.name,
            direct_write: false,
        };
        pass.taint(&info.func.body, &env, info.module, false);
    }
    diags
}

#[cfg(test)]
#[path = "taint_tests.rs"]
mod tests;
