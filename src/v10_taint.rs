//! Interprocedural taint summary for v1.0 checks (parameters, returns, writes).

use std::collections::{HashMap, HashSet};

use crate::v10::ast::*;

#[derive(Clone, Debug, Default)]
pub struct TaintSummary {
    pub params: HashMap<String, Vec<bool>>,
    pub ret: HashMap<String, bool>,
    pub writes: HashMap<String, bool>,
}

struct Pass<'a> {
    sigs: &'a HashMap<String, Vec<String>>,
    ret: &'a HashMap<String, bool>,
    next_params: &'a mut HashMap<String, Vec<bool>>,
    changed: &'a mut bool,
    callees: HashSet<String>,
    direct_write: bool,
}

impl<'a> Pass<'a> {
    fn update_param(&mut self, callee: &str, idx: usize) {
        let known = self
            .sigs
            .get(callee)
            .map(|p| idx < p.len())
            .unwrap_or(false);
        if !known {
            return;
        }
        if let Some(flags) = self.next_params.get_mut(callee) {
            if let Some(slot) = flags.get_mut(idx) {
                if !*slot {
                    *slot = true;
                    *self.changed = true;
                }
            }
        }
    }

    fn taint_call(&mut self, name: &str, args: &[VExpr], env: &HashMap<String, bool>) -> bool {
        let mut arg_taint = false;
        for (i, arg) in args.iter().enumerate() {
            let t = self.taint(arg, env);
            if t {
                self.update_param(name, i);
            }
            arg_taint |= t;
        }
        self.callees.insert(name.to_string());
        arg_taint || self.ret.get(name).copied().unwrap_or(false)
    }

    fn taint(&mut self, e: &VExpr, env: &HashMap<String, bool>) -> bool {
        match &e.kind {
            VExprKind::Lit(_) => false,
            VExprKind::Ident(name) => env.get(name).copied().unwrap_or(false),
            VExprKind::Let(binds, body) => {
                let mut local = env.clone();
                for b in binds {
                    let t = self.taint(&b.init, &local);
                    local.insert(b.name.clone(), t);
                }
                self.taint(body, &local)
            }
            VExprKind::If(c, t, el) => {
                let ct = self.taint(c, env);
                let tt = self.taint(t, env);
                let et = self.taint(el, env);
                ct || tt || et
            }
            VExprKind::Ret(x) => self.taint(x, env),
            VExprKind::Bin(_, a, b) => {
                let at = self.taint(a, env);
                let bt = self.taint(b, env);
                at || bt
            }
            VExprKind::Not(x)
            | VExprKind::Cast(_, x)
            | VExprKind::BytesLen(x)
            | VExprKind::Len(x) => self.taint(x, env),
            VExprKind::ReadFile(path) => {
                let _ = self.taint(path, env);
                true
            }
            VExprKind::FileExists(path) => self.taint(path, env),
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
                self.direct_write = true;
                let at = self.taint(a, env);
                let bt = self.taint(b, env);
                let _ = (at, bt);
                false
            }
            VExprKind::Call(name, args) => self.taint_call(name, args, env),
            VExprKind::Loop(l) => {
                let st = self.taint(&l.start, env);
                let en = self.taint(&l.end, env);
                let init = self.taint(&l.init, env);
                let mut local = env.clone();
                local.insert(l.index.clone(), false);
                local.insert(l.acc.clone(), init);
                let step = self.taint(&l.step, &local);
                init || st || en || step
            }
            VExprKind::ByteAtOr(a, b, c)
            | VExprKind::GetOr(a, b, c)
            | VExprKind::SetOr(a, b, c) => {
                let at = self.taint(a, env);
                let bt = self.taint(b, env);
                let ct = self.taint(c, env);
                at || bt || ct
            }
            VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
                let mut t = false;
                for el in elems {
                    t |= self.taint(el, env);
                }
                t
            }
            VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
                let t = self.taint(a, env);
                self.callees.insert(cb.clone());
                if t {
                    self.update_param(cb, 0);
                }
                t
            }
            VExprKind::Fold(cb, init, a) => {
                let it = self.taint(init, env);
                let at = self.taint(a, env);
                self.callees.insert(cb.clone());
                if it {
                    self.update_param(cb, 0);
                }
                if at {
                    self.update_param(cb, 1);
                }
                it || at
            }
        }
    }
}

pub fn analyze(module: &VModule) -> TaintSummary {
    let mut sigs: HashMap<String, Vec<String>> = HashMap::new();
    let mut params: HashMap<String, Vec<bool>> = HashMap::new();
    let mut ret: HashMap<String, bool> = HashMap::new();
    let mut writes: HashMap<String, bool> = HashMap::new();
    for f in &module.functions {
        sigs.insert(
            f.name.clone(),
            f.params.iter().map(|p| p.name.clone()).collect(),
        );
        params.insert(f.name.clone(), vec![false; f.params.len()]);
        ret.insert(f.name.clone(), false);
        writes.insert(f.name.clone(), false);
    }
    loop {
        let mut next_params = params.clone();
        let mut next_ret = ret.clone();
        let mut changed = false;
        let mut direct: HashMap<String, bool> = HashMap::new();
        let mut calls: HashMap<String, HashSet<String>> = HashMap::new();
        for f in &module.functions {
            let flags = params.get(&f.name).cloned().unwrap_or_default();
            let env: HashMap<String, bool> = f
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name.clone(), flags.get(i).copied().unwrap_or(false)))
                .collect();
            let mut pass = Pass {
                sigs: &sigs,
                ret: &ret,
                next_params: &mut next_params,
                changed: &mut changed,
                callees: HashSet::new(),
                direct_write: false,
            };
            let tainted = pass.taint(&f.body, &env);
            let direct_write = pass.direct_write;
            let callees = pass.callees.clone();
            drop(pass);
            if tainted && !ret.get(&f.name).copied().unwrap_or(false) {
                next_ret.insert(f.name.clone(), true);
                changed = true;
            }
            direct.insert(f.name.clone(), direct_write);
            calls.insert(f.name.clone(), callees);
        }
        let mut next_writes = writes.clone();
        for f in &module.functions {
            let mut has = direct.get(&f.name).copied().unwrap_or(false);
            if !has {
                if let Some(cs) = calls.get(&f.name) {
                    for c in cs {
                        if writes.get(c).copied().unwrap_or(false) {
                            has = true;
                            break;
                        }
                    }
                }
            }
            if has && !writes.get(&f.name).copied().unwrap_or(false) {
                next_writes.insert(f.name.clone(), true);
                changed = true;
            }
        }
        params = next_params;
        ret = next_ret;
        writes = next_writes;
        if !changed {
            break;
        }
    }
    TaintSummary {
        params,
        ret,
        writes,
    }
}
