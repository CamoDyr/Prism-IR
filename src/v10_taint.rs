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
    ret_tainted: bool,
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

    fn call(
        &mut self,
        name: &str,
        args: &[VExpr],
        env: &HashMap<String, bool>,
        cond: bool,
    ) -> (bool, bool) {
        let mut arg_taint = false;
        let mut escape = false;
        for (i, arg) in args.iter().enumerate() {
            let (t, e) = self.taint_expr(arg, env, cond || escape);
            if t {
                self.update_param(name, i);
            }
            arg_taint |= t;
            escape |= e;
        }
        self.callees.insert(name.to_string());
        let ret = self.ret.get(name).copied().unwrap_or(false);
        (arg_taint || ret || escape, escape)
    }

    fn taint_expr(&mut self, e: &VExpr, env: &HashMap<String, bool>, cond: bool) -> (bool, bool) {
        match &e.kind {
            VExprKind::Lit(_) => (false, false),
            VExprKind::Ident(name) => (env.get(name).copied().unwrap_or(false), false),
            VExprKind::Let(binds, body) => {
                let mut local = env.clone();
                let mut escape = false;
                for b in binds {
                    let (t, e2) = self.taint_expr(&b.init, &local, cond || escape);
                    local.insert(b.name.clone(), t);
                    escape |= e2;
                }
                let (bt, be) = self.taint_expr(body, &local, cond || escape);
                (bt || escape, escape || be)
            }
            VExprKind::If(c, t, el) => {
                let (ct, ce) = self.taint_expr(c, env, cond);
                let branch = cond || ct || ce;
                let (tt, te) = self.taint_expr(t, env, branch);
                let (et, ee) = self.taint_expr(el, env, branch);
                (ct || tt || et || ce || te || ee, ce || te || ee)
            }
            VExprKind::Ret(x) => {
                let (xt, xe) = self.taint_expr(x, env, cond);
                if cond || xt || xe {
                    self.ret_tainted = true;
                }
                (xt || cond || xe, cond || xe)
            }
            VExprKind::Bin(op, a, b) => {
                let short = matches!(op, crate::ast::BinOp::And | crate::ast::BinOp::Or);
                let (at, ae) = self.taint_expr(a, env, cond);
                let bc = cond || ae || (short && at);
                let (bt, be) = self.taint_expr(b, env, bc);
                (at || bt || ae || be, ae || be)
            }
            VExprKind::Not(x)
            | VExprKind::Cast(_, x)
            | VExprKind::BytesLen(x)
            | VExprKind::Len(x) => {
                let (t, e2) = self.taint_expr(x, env, cond);
                (t || e2, e2)
            }
            VExprKind::ReadFile(path) => {
                let (_, pe) = self.taint_expr(path, env, cond);
                (true, pe)
            }
            VExprKind::FileExists(path) => {
                let (_, pe) = self.taint_expr(path, env, cond);
                (true, pe)
            }
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
                self.direct_write = true;
                let (_, ae) = self.taint_expr(a, env, cond);
                let (_, be) = self.taint_expr(b, env, cond || ae);
                (true, ae || be)
            }
            VExprKind::Call(name, args) => self.call(name, args, env, cond),
            VExprKind::Loop(l) => {
                let (st, se) = self.taint_expr(&l.start, env, cond);
                let (en, ee) = self.taint_expr(&l.end, env, cond || se);
                let (init, ie) = self.taint_expr(&l.init, env, cond || se || ee);
                let mut local = env.clone();
                local.insert(l.index.clone(), st || en);
                local.insert(l.acc.clone(), init || se || ee);
                let step_cond = cond || st || en || init || se || ee || ie;
                let (step, spe) = self.taint_expr(&l.step, &local, step_cond);
                let esc = se || ee || ie || spe;
                (init || st || en || step || esc, esc)
            }
            VExprKind::ByteAtOr(a, b, c)
            | VExprKind::GetOr(a, b, c)
            | VExprKind::SetOr(a, b, c) => {
                let (at, ae) = self.taint_expr(a, env, cond);
                let (bt, be) = self.taint_expr(b, env, cond || ae);
                let (ct, ce) = self.taint_expr(c, env, cond || ae || be);
                (at || bt || ct || ae || be || ce, ae || be || ce)
            }
            VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
                let mut t = false;
                let mut esc = false;
                for el in elems {
                    let (et, ee) = self.taint_expr(el, env, cond || esc);
                    t |= et;
                    esc |= ee;
                }
                (t || esc, esc)
            }
            VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
                let (t, esc) = self.taint_expr(a, env, cond);
                let cb_ret = self.ret.get(cb).copied().unwrap_or(false);
                self.callees.insert(cb.clone());
                if t {
                    self.update_param(cb, 0);
                }
                (t || esc || cb_ret, esc)
            }
            VExprKind::Fold(cb, init, a) => {
                let (it, ie) = self.taint_expr(init, env, cond);
                let (at, ae) = self.taint_expr(a, env, cond || ie);
                self.callees.insert(cb.clone());
                if it {
                    self.update_param(cb, 0);
                }
                if at {
                    self.update_param(cb, 1);
                }
                let esc = ie || ae;
                (
                    it || at || esc || self.ret.get(cb).copied().unwrap_or(false),
                    esc,
                )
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
                ret_tainted: false,
            };
            let (tainted, _) = pass.taint_expr(&f.body, &env, false);
            let ret_value = tainted || pass.ret_tainted;
            let direct_write = pass.direct_write;
            let callees = pass.callees.clone();
            drop(pass);
            if ret_value && !ret.get(&f.name).copied().unwrap_or(false) {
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
