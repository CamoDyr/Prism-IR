//! VibeMap builder for v1.0 profiles (v10 and sw-gb): stack, taint and call graph.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::diagnostics::{DiagMode, Diagnostic};
use crate::v10::profile::Profile;
use crate::vibemap::{
    MapEdge, MapModule, MapNode, MapTaint, MapTaintSummary, ProgramMap, STACK_BUDGET_SWGB,
};

use crate::vibemap_v10_walk::{collect_calls, expr_string, has_loop, io_forms, trunc};

pub(crate) fn build_v10(
    src: &str,
    lib_dir: Option<&Path>,
    profile: Profile,
    _mode: DiagMode,
) -> Result<ProgramMap, Vec<Diagnostic>> {
    let checked = crate::v10::check::check_source(profile, src, lib_dir);
    if checked.module.functions.is_empty() && !checked.diagnostics.is_empty() {
        return Err(checked.diagnostics);
    }
    let module = &checked.module;
    let taint_summary = crate::v10::taint::analyze(module);
    let stack_usage = crate::v10::stack::usage(module);
    let local: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    let source_sha256 = crate::sha256::sha256_hex(src.as_bytes());
    let mut module_names: Vec<String> = Vec::new();
    let mut module_kinds: HashMap<String, (&'static str, String, String, Vec<String>)> =
        HashMap::new();
    for (i, f) in module.functions.iter().enumerate() {
        let origin = checked
            .origins
            .get(i)
            .cloned()
            .unwrap_or_else(|| "main".into());
        if !module_names.contains(&origin) {
            module_names.push(origin.clone());
        }
        let exported = checked
            .libraries
            .iter()
            .any(|lib| lib.name == origin && lib.exports.iter().any(|x| x == &f.name));
        module_kinds
            .entry(origin.clone())
            .or_insert_with(|| ("main", String::new(), source_sha256.clone(), Vec::new()));
        if exported {
            if let Some(lib) = checked.libraries.iter().find(|l| l.name == origin) {
                module_kinds.insert(
                    origin.clone(),
                    (
                        "library",
                        lib.file_name.clone(),
                        lib.source_sha256.clone(),
                        lib.exports.clone(),
                    ),
                );
            }
        }
        let _ = f.line;
    }
    let mut nodes: Vec<MapNode> = Vec::new();
    let mut ids: HashMap<String, String> = HashMap::new();
    for (i, f) in module.functions.iter().enumerate() {
        let origin = checked
            .origins
            .get(i)
            .cloned()
            .unwrap_or_else(|| "main".into());
        let id = format!("{}::{}", origin, f.name);
        ids.insert(f.name.clone(), id.clone());
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| format!("{}:{}", p.name, p.ty.label()))
            .collect();
        let taint = MapTaint {
            params: f
                .params
                .iter()
                .enumerate()
                .filter(|(idx, _)| {
                    taint_summary
                        .params
                        .get(&f.name)
                        .and_then(|v| v.get(*idx))
                        .copied()
                        .unwrap_or(false)
                })
                .map(|(_, p)| p.name.clone())
                .collect(),
            ret: taint_summary.ret.get(&f.name).copied().unwrap_or(false),
            writes: taint_summary.writes.get(&f.name).copied().unwrap_or(false),
        };
        let stack = stack_usage.get(&f.name);
        let signature = format!("{} ({}) -> {}", f.name, params.join(", "), f.ret.label());
        nodes.push(MapNode {
            id,
            module: origin.clone(),
            name: f.name.clone(),
            cap: f.cap.clone().unwrap_or_else(|| "none".into()),
            params,
            ret: f.ret.label(),
            line: f.line,
            col: f.col,
            pre: f.pres.len(),
            post: f.posts.len(),
            pre_exprs: f
                .pres
                .iter()
                .map(|c| trunc(&expr_string(&c.expr), 240))
                .collect(),
            post_exprs: f
                .posts
                .iter()
                .map(|c| trunc(&expr_string(&c.expr), 240))
                .collect(),
            examples: f.examples.len(),
            exported: checked
                .libraries
                .iter()
                .any(|l| l.name == origin && l.exports.iter().any(|x| x == &f.name)),
            has_loop: has_loop(&f.body),
            io_forms: io_forms(f),
            calls: Vec::new(),
            callers: Vec::new(),
            signature,
            stack_bytes: stack.map(|u| u.chain_bytes).unwrap_or(0),
            call_depth: stack.map(|u| u.call_depth).unwrap_or(1),
            taint,
        });
    }
    let mut edges: Vec<MapEdge> = Vec::new();
    let mut edge_index: HashMap<(String, String), usize> = HashMap::new();
    let mut call_sites = 0usize;
    for f in &module.functions {
        let Some(from) = ids.get(&f.name).cloned() else {
            continue;
        };
        let mut calls = Vec::new();
        collect_calls(&f.body, &local, &mut calls);
        for (callee, line, col) in calls {
            let Some(to) = ids.get(&callee).cloned() else {
                continue;
            };
            call_sites += 1;
            let key = (from.clone(), to.clone());
            if let Some(&idx) = edge_index.get(&key) {
                edges[idx].count += 1;
            } else {
                edge_index.insert(key, edges.len());
                edges.push(MapEdge {
                    from: from.clone(),
                    to,
                    line,
                    col,
                    count: 1,
                });
            }
        }
    }
    let node_idx: HashMap<String, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    for e in &edges {
        if let (Some(&si), Some(&ti)) = (node_idx.get(&e.from), node_idx.get(&e.to)) {
            nodes[si].calls.push(e.to.clone());
            nodes[ti].callers.push(e.from.clone());
        }
    }
    let mut modules = Vec::new();
    for name in &module_names {
        let (kind, file, sha, exports) = module_kinds.get(name).cloned().unwrap_or((
            "main",
            String::new(),
            source_sha256.clone(),
            Vec::new(),
        ));
        let functions = nodes.iter().filter(|n| &n.module == name).count();
        modules.push(MapModule {
            name: name.clone(),
            kind,
            file,
            sha256: sha,
            exports,
            functions,
        });
    }
    let tests: usize = module.functions.iter().map(|f| f.examples.len()).sum();
    let mut diagnostics: Vec<String> = Vec::new();
    for d in &checked.diagnostics {
        if !diagnostics.contains(&d.code) {
            diagnostics.push(d.code.clone());
        }
    }
    let mut map = ProgramMap {
        profile: profile.as_str().to_string(),
        source_sha256,
        modules,
        functions: nodes.len(),
        nodes,
        edges,
        tests,
        call_sites,
        stack_budget_bytes: profile.is_sw_gb().then_some(STACK_BUDGET_SWGB),
        stack_used_bytes: 0,
        max_call_depth: 0,
        taint: MapTaintSummary::default(),
        diagnostics,
    };
    map.stack_used_bytes = map.nodes.iter().map(|n| n.stack_bytes).max().unwrap_or(0);
    map.max_call_depth = map.nodes.iter().map(|n| n.call_depth).max().unwrap_or(0);
    map.summarize_taint();
    Ok(map)
}
