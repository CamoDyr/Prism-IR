//! Static 65536-byte stack budget accounting for the sw-gb profile (R27).

use std::collections::{HashMap, HashSet};

use crate::diagnostics::Diagnostic;
use crate::v10::ast::*;
use crate::v10::profile::{Profile, SW_GB_STACK_BYTES};

#[path = "v10_stack_cost.rs"]
mod cost;
use cost::{count_locals, edges_of, expr_temps};

const FRAME_OVERHEAD_BYTES: usize = 256;

fn frame_bytes(f: &VFunc) -> usize {
    let mut total = f.ret.size_bytes().saturating_add(FRAME_OVERHEAD_BYTES);
    for p in &f.params {
        total = total.saturating_add(p.ty.size_bytes());
    }
    let mut locals = 0usize;
    let param_names: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
    for p in &f.params {
        total = total.saturating_add(p.ty.size_bytes());
    }
    count_locals(&f.body, &mut locals);
    let mut temps = expr_temps(&f.body, &param_names);
    for c in f.pres.iter().chain(f.posts.iter()) {
        count_locals(&c.expr, &mut locals);
        temps = temps.saturating_add(expr_temps(&c.expr, &param_names));
    }
    total.saturating_add(locals).saturating_add(temps)
}

#[derive(Clone, Debug, Default)]
pub struct StackUsage {
    pub chain_bytes: usize,
    pub call_depth: usize,
}

/// Per-function static stack-chain and call-depth accounting (no diagnostics).
pub fn usage(module: &VModule) -> HashMap<String, StackUsage> {
    let local: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    let mut frames = HashMap::new();
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    for f in &module.functions {
        frames.insert(f.name.clone(), frame_bytes(f));
        let mut out = Vec::new();
        edges_of(&f.body, &local, &mut out);
        for c in f.pres.iter().chain(f.posts.iter()) {
            edges_of(&c.expr, &local, &mut out);
        }
        edges.insert(f.name.clone(), out);
    }
    fn worst(
        name: &str,
        frames: &HashMap<String, usize>,
        edges: &HashMap<String, Vec<String>>,
        visiting: &mut HashSet<String>,
    ) -> (usize, usize) {
        if !visiting.insert(name.to_string()) {
            return (0, 0);
        }
        let mut child_bytes = 0usize;
        let mut child_depth = 0usize;
        if let Some(nexts) = edges.get(name) {
            for n in nexts {
                let (b, d) = worst(n, frames, edges, visiting);
                child_bytes = child_bytes.max(b);
                child_depth = child_depth.max(d);
            }
        }
        visiting.remove(name);
        let frame = frames.get(name).copied().unwrap_or(0);
        (
            frame.saturating_add(child_bytes),
            child_depth.saturating_add(1),
        )
    }
    let mut out = HashMap::new();
    for f in &module.functions {
        let mut visiting = HashSet::new();
        let (chain_bytes, call_depth) = worst(&f.name, &frames, &edges, &mut visiting);
        out.insert(
            f.name.clone(),
            StackUsage {
                chain_bytes,
                call_depth,
            },
        );
    }
    out
}

pub fn check(profile: Profile, module: &VModule, diags: &mut Vec<Diagnostic>) {
    if !profile.is_sw_gb() {
        return;
    }
    let usage = usage(module);
    for f in &module.functions {
        let total = usage.get(&f.name).map(|u| u.chain_bytes).unwrap_or(0);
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
