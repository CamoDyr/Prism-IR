//! Static 65536-byte stack budget accounting for the sw-gb profile (R27).

use std::collections::{HashMap, HashSet};

use crate::diagnostics::Diagnostic;
use crate::v10::ast::*;
use crate::v10::profile::{Profile, SW_GB_STACK_BYTES};

fn expr_temps(e: &VExpr) -> usize {
    let mut total = match &e.ty {
        Some(Ty::Arr(_, _)) | Some(Ty::Bytes { .. }) => {
            e.ty.as_ref().map(|t| t.size_bytes()).unwrap_or(0)
        }
        _ => 0,
    };
    match &e.kind {
        VExprKind::Let(bs, body) => {
            for b in bs {
                total = total.saturating_add(expr_temps(&b.init));
            }
            total = total.saturating_add(expr_temps(body));
        }
        VExprKind::If(c, t, el) => {
            total = total
                .saturating_add(expr_temps(c))
                .saturating_add(expr_temps(t))
                .saturating_add(expr_temps(el));
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => total = total.saturating_add(expr_temps(x)),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            total = total
                .saturating_add(expr_temps(a))
                .saturating_add(expr_temps(b));
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            total = total
                .saturating_add(expr_temps(a))
                .saturating_add(expr_temps(b))
                .saturating_add(expr_temps(c));
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                total = total.saturating_add(expr_temps(a));
            }
        }
        VExprKind::Fold(_, init, arr) => {
            total = total
                .saturating_add(expr_temps(init))
                .saturating_add(expr_temps(arr));
        }
        VExprKind::Loop(l) => {
            total = total
                .saturating_add(expr_temps(&l.start))
                .saturating_add(expr_temps(&l.end))
                .saturating_add(expr_temps(&l.init))
                .saturating_add(expr_temps(&l.step));
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
    total
}

fn edges_of(e: &VExpr, local: &HashSet<String>, out: &mut Vec<String>) {
    match &e.kind {
        VExprKind::Call(name, args) => {
            if local.contains(name) {
                out.push(name.clone());
            }
            for a in args {
                edges_of(a, local, out);
            }
        }
        VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
            if local.contains(cb) {
                out.push(cb.clone());
            }
            edges_of(a, local, out);
        }
        VExprKind::Fold(cb, init, a) => {
            if local.contains(cb) {
                out.push(cb.clone());
            }
            edges_of(init, local, out);
            edges_of(a, local, out);
        }
        VExprKind::Let(bs, body) => {
            for b in bs {
                edges_of(&b.init, local, out);
            }
            edges_of(body, local, out);
        }
        VExprKind::If(c, t, el) => {
            edges_of(c, local, out);
            edges_of(t, local, out);
            edges_of(el, local, out);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => edges_of(x, local, out),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            edges_of(a, local, out);
            edges_of(b, local, out);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            edges_of(a, local, out);
            edges_of(b, local, out);
            edges_of(c, local, out);
        }
        VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                edges_of(a, local, out);
            }
        }
        VExprKind::Loop(l) => {
            edges_of(&l.start, local, out);
            edges_of(&l.end, local, out);
            edges_of(&l.init, local, out);
            edges_of(&l.step, local, out);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

fn frame_bytes(f: &VFunc) -> usize {
    let mut total = f.ret.size_bytes();
    for p in &f.params {
        total = total.saturating_add(p.ty.size_bytes());
    }
    // Local slots are counted in addition to their initializer temporary slots.
    fn count_locals(e: &VExpr, total: &mut usize) {
        match &e.kind {
            VExprKind::Let(bs, body) => {
                for b in bs {
                    *total = total.saturating_add(b.ty.size_bytes());
                    count_locals(&b.init, total);
                }
                count_locals(body, total);
            }
            VExprKind::If(c, t, el) => {
                count_locals(c, total);
                count_locals(t, total);
                count_locals(el, total);
            }
            VExprKind::Ret(x)
            | VExprKind::Not(x)
            | VExprKind::Cast(_, x)
            | VExprKind::ReadFile(x)
            | VExprKind::FileExists(x)
            | VExprKind::BytesLen(x)
            | VExprKind::Len(x)
            | VExprKind::Map(_, x)
            | VExprKind::Filter(_, x) => count_locals(x, total),
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
                count_locals(a, total);
                count_locals(b, total);
            }
            VExprKind::ByteAtOr(a, b, c)
            | VExprKind::GetOr(a, b, c)
            | VExprKind::SetOr(a, b, c) => {
                count_locals(a, total);
                count_locals(b, total);
                count_locals(c, total);
            }
            VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
                for a in args {
                    count_locals(a, total);
                }
            }
            VExprKind::Fold(_, init, arr) => {
                count_locals(init, total);
                count_locals(arr, total);
            }
            VExprKind::Loop(l) => {
                count_locals(&l.start, total);
                count_locals(&l.end, total);
                count_locals(&l.init, total);
                count_locals(&l.step, total);
            }
            VExprKind::Lit(_) | VExprKind::Ident(_) => {}
        }
    }
    count_locals(&f.body, &mut total);
    total.saturating_add(expr_temps(&f.body))
}

pub fn check(profile: Profile, module: &VModule, diags: &mut Vec<Diagnostic>) {
    if !profile.is_sw_gb() {
        return;
    }
    let local: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    let mut frames = HashMap::new();
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    for f in &module.functions {
        frames.insert(f.name.clone(), frame_bytes(f));
        let mut out = Vec::new();
        edges_of(&f.body, &local, &mut out);
        edges.insert(f.name.clone(), out);
    }
    fn worst(
        name: &str,
        frames: &HashMap<String, usize>,
        edges: &HashMap<String, Vec<String>>,
        visiting: &mut HashSet<String>,
    ) -> usize {
        if !visiting.insert(name.to_string()) {
            return 0;
        }
        let mut child_max = 0usize;
        if let Some(nexts) = edges.get(name) {
            for n in nexts {
                child_max = child_max.max(worst(n, frames, edges, visiting));
            }
        }
        visiting.remove(name);
        frames
            .get(name)
            .copied()
            .unwrap_or(0)
            .saturating_add(child_max)
    }
    for f in &module.functions {
        let mut visiting = HashSet::new();
        let total = worst(&f.name, &frames, &edges, &mut visiting);
        if total > SW_GB_STACK_BYTES {
            diags.push(Diagnostic::new(
                "E_STACK_BUDGET",
                &f.name,
                f.line,
                f.col,
                format!(
                    "sw-gb static stack budget exceeded: {} bytes (limit {})",
                    total, SW_GB_STACK_BYTES
                ),
                "Reduce array/bytes capacities, parameters, locals or call-chain temporaries.",
            ));
        }
    }
}
