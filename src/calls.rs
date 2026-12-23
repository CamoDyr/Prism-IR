//! Intra-module call graph: signatures, recursion and capability propagation.

use std::collections::HashMap;

use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::loop_check::{check_loops, contains_loop};

#[derive(Clone, Debug)]
pub struct FnSig {
    pub params: Vec<Type>,
    pub ret: Type,
    pub cap: String,
}

pub fn signatures(module: &Module) -> HashMap<String, FnSig> {
    module
        .functions
        .iter()
        .map(|f| {
            (
                f.name.clone(),
                FnSig {
                    params: f.params.iter().map(|p| p.ty).collect(),
                    ret: f.ret,
                    cap: f
                        .caps
                        .first()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "none".into()),
                },
            )
        })
        .collect()
}

fn cap_level(cap: &str) -> u8 {
    match cap {
        "fs_write" => 2,
        "fs_read" => 1,
        _ => 0,
    }
}

fn fn_cap(f: &Func) -> &str {
    f.caps.first().map(|c| c.name.as_str()).unwrap_or("none")
}

pub fn check(module: &Module) -> Vec<Diagnostic> {
    check_with_imports(module, &HashMap::new(), &HashMap::new())
}

pub fn check_with_imports(
    module: &Module,
    imported_sigs: &HashMap<String, FnSig>,
    imported_loops: &HashMap<String, bool>,
) -> Vec<Diagnostic> {
    let mut sigs = signatures(module);
    for (name, sig) in imported_sigs {
        sigs.insert(name.clone(), sig.clone());
    }
    let idx: HashMap<&str, usize> = module
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let n = module.functions.len();
    let mut diags = Vec::new();
    let mut edges: Vec<Vec<(usize, &Expr)>> = vec![Vec::new(); n];
    let mut has_loop: Vec<bool> = module
        .functions
        .iter()
        .map(|f| contains_loop(&f.body))
        .collect();
    for (i, f) in module.functions.iter().enumerate() {
        let caller_cap = fn_cap(f);
        let mut calls = Vec::new();
        collect_call_exprs(&f.body, &mut calls);
        for e in calls {
            if let ExprKind::Call(c) = &e.kind {
                if let Some(sig) = sigs.get(&c.name) {
                    let callee_cap = sig.cap.as_str();
                    if cap_level(caller_cap) < cap_level(callee_cap) {
                        diags.push(Diagnostic::new(
                            "E_CAP_DENIED",
                            &e.node(),
                            e.line,
                            e.col,
                            format!(
                                "Function '{}' has (cap {}) but calls '{}' with (cap {})",
                                f.name, caller_cap, c.name, callee_cap
                            ),
                            "Caller capability must cover callee: none < fs_read < fs_write.",
                        ));
                    }
                }
                if let Some(&j) = idx.get(c.name.as_str()) {
                    edges[i].push((j, e));
                } else if imported_loops.get(&c.name).copied().unwrap_or(false) {
                    has_loop[i] = true;
                }
            }
        }
    }
    loop {
        let mut changed = false;
        for i in 0..n {
            if !has_loop[i] && edges[i].iter().any(|(j, _)| has_loop[*j]) {
                has_loop[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut loop_by_name: HashMap<String, bool> = module
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), has_loop[i]))
        .collect();
    for (name, has) in imported_loops {
        loop_by_name.insert(name.clone(), *has);
    }
    let mut state = vec![0u8; n];
    let mut stack = Vec::new();
    for i in 0..n {
        if state[i] == 0 {
            dfs_cycles(i, &edges, &mut state, &mut stack, module, &mut diags);
        }
    }
    for f in &module.functions {
        check_loops(&f.body, false, fn_cap(f), &sigs, &loop_by_name, &mut diags);
    }
    diags
}

fn dfs_cycles(
    i: usize,
    edges: &[Vec<(usize, &Expr)>],
    state: &mut [u8],
    stack: &mut Vec<usize>,
    module: &Module,
    diags: &mut Vec<Diagnostic>,
) {
    state[i] = 1;
    stack.push(i);
    for (j, e) in &edges[i] {
        if state[*j] == 0 {
            dfs_cycles(*j, edges, state, stack, module, diags);
        } else if state[*j] == 1 {
            let pos = stack.iter().position(|x| x == j).unwrap_or(0);
            let mut path: Vec<String> = stack[pos..]
                .iter()
                .map(|&x| module.functions[x].name.clone())
                .collect();
            path.push(module.functions[*j].name.clone());
            diags.push(Diagnostic::new(
                "E_RECURSION",
                &e.node(),
                e.line,
                e.col,
                format!("Recursive call cycle is forbidden: {}", path.join(" -> ")),
                "Direct and mutual recursion are forbidden in v0.3; remove the call cycle.",
            ));
        }
    }
    stack.pop();
    state[i] = 2;
}

pub(crate) fn collect_call_exprs<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match &e.kind {
        ExprKind::Call(c) => {
            out.push(e);
            for a in &c.args {
                collect_call_exprs(a, out);
            }
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                collect_call_exprs(&b.init, out);
            }
            collect_call_exprs(body, out);
        }
        ExprKind::If(c, t, el) => {
            collect_call_exprs(c, out);
            collect_call_exprs(t, out);
            collect_call_exprs(el, out);
        }
        ExprKind::Binary(_, l, r) => {
            collect_call_exprs(l, out);
            collect_call_exprs(r, out);
        }
        ExprKind::Not(x)
        | ExprKind::ToF64(x)
        | ExprKind::Ret(x)
        | ExprKind::ReadFile(x)
        | ExprKind::FileExists(x) => collect_call_exprs(x, out),
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => {
            collect_call_exprs(a, out);
            collect_call_exprs(b, out);
        }
        ExprKind::Loop(l) => {
            collect_call_exprs(&l.start, out);
            collect_call_exprs(&l.end, out);
            collect_call_exprs(&l.init, out);
            collect_call_exprs(&l.step, out);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}
