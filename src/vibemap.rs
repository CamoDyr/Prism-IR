//! VibeMap Native data model: deterministic program/call-graph map for `prism map`.

use std::collections::HashMap;

use crate::ast::*;
use crate::diagnostics::{sort_diagnostics, DiagMode, Diagnostic};
use crate::lel::Program;

pub struct MapModule {
    pub name: String,
    pub kind: &'static str,
    pub file: String,
    pub sha256: String,
    pub exports: Vec<String>,
    pub functions: usize,
}

pub struct MapNode {
    pub id: String,
    pub module: String,
    pub name: String,
    pub cap: String,
    pub params: Vec<String>,
    pub ret: String,
    pub line: usize,
    pub col: usize,
    pub pre: usize,
    pub post: usize,
    pub examples: usize,
    pub exported: bool,
    pub has_loop: bool,
    pub io_forms: Vec<String>,
    pub calls: Vec<String>,
    pub callers: Vec<String>,
}

pub struct MapEdge {
    pub from: String,
    pub to: String,
    pub line: usize,
    pub col: usize,
    pub count: usize,
}

pub struct ProgramMap {
    pub source_sha256: String,
    pub modules: Vec<MapModule>,
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    pub functions: usize,
    pub tests: usize,
    pub call_sites: usize,
}

type ModEntry<'a> = (
    String,
    &'static str,
    String,
    String,
    Vec<String>,
    &'a Module,
);

fn collect_io(e: &Expr, seen: &mut [bool; 4]) {
    match &e.kind {
        ExprKind::ReadFile(x) => {
            seen[0] = true;
            collect_io(x, seen);
        }
        ExprKind::WriteFile(a, b) => {
            seen[1] = true;
            collect_io(a, seen);
            collect_io(b, seen);
        }
        ExprKind::AppendFile(a, b) => {
            seen[2] = true;
            collect_io(a, seen);
            collect_io(b, seen);
        }
        ExprKind::FileExists(x) => {
            seen[3] = true;
            collect_io(x, seen);
        }
        ExprKind::Not(x) | ExprKind::ToF64(x) | ExprKind::Ret(x) => collect_io(x, seen),
        ExprKind::Binary(_, l, r) => {
            collect_io(l, seen);
            collect_io(r, seen);
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                collect_io(&b.init, seen);
            }
            collect_io(body, seen);
        }
        ExprKind::If(c, t, el) => {
            collect_io(c, seen);
            collect_io(t, seen);
            collect_io(el, seen);
        }
        ExprKind::Call(c) => {
            for a in &c.args {
                collect_io(a, seen);
            }
        }
        ExprKind::Loop(l) => {
            collect_io(&l.start, seen);
            collect_io(&l.end, seen);
            collect_io(&l.init, seen);
            collect_io(&l.step, seen);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}

fn io_forms(f: &Func) -> Vec<String> {
    let mut seen = [false; 4];
    collect_io(&f.body, &mut seen);
    seen.iter()
        .zip(["read-file", "write-file", "append-file", "file-exists"])
        .filter(|(used, _)| **used)
        .map(|(_, name)| name.to_string())
        .collect()
}

fn build(program: &Program, src: &str) -> ProgramMap {
    let mut modules: Vec<MapModule> = Vec::new();
    let mut nodes: Vec<MapNode> = Vec::new();
    let mut ids: HashMap<(usize, String), String> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut test_count = 0usize;
    let main_src_hash = crate::sha256::sha256_hex(src.as_bytes());
    let mut all_modules: Vec<ModEntry> = Vec::new();
    all_modules.push((
        "main".to_string(),
        "main",
        String::new(),
        main_src_hash.clone(),
        Vec::new(),
        &program.main,
    ));
    for lib in &program.libs {
        all_modules.push((
            lib.name.clone(),
            "library",
            lib.file_name.clone(),
            lib.source_sha256.clone(),
            lib.module
                .lib
                .as_ref()
                .map(|l| l.exports.clone())
                .unwrap_or_default(),
            &lib.module,
        ));
    }
    for (mi, (mname, mkind, mfile, mhash, mexports, module)) in all_modules.iter().enumerate() {
        names.push(mname.clone());
        modules.push(MapModule {
            name: mname.clone(),
            kind: mkind,
            file: mfile.clone(),
            sha256: mhash.clone(),
            exports: mexports.clone(),
            functions: module.functions.len(),
        });
        for f in &module.functions {
            let id = format!("{}::{}", mname, f.name);
            ids.insert((mi, f.name.clone()), id.clone());
            test_count += f.examples.len();
            let cap = f.caps.first().map(|c| c.name.as_str()).unwrap_or("none");
            nodes.push(MapNode {
                id,
                module: mname.clone(),
                name: f.name.clone(),
                cap: cap.to_string(),
                params: f
                    .params
                    .iter()
                    .map(|p| format!("{}:{}", p.name, p.ty.as_str()))
                    .collect(),
                ret: f.ret.as_str().to_string(),
                line: f.line,
                col: f.col,
                pre: f.pres.len(),
                post: f.posts.len(),
                examples: f.examples.len(),
                exported: mexports.contains(&f.name),
                has_loop: crate::loop_check::contains_loop(&f.body),
                io_forms: io_forms(f),
                calls: Vec::new(),
                callers: Vec::new(),
            });
        }
    }
    let mut call_maps: Vec<HashMap<String, String>> = vec![HashMap::new(); names.len()];
    let lib_index: HashMap<String, usize> = names
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, n)| (n.clone(), i))
        .collect();
    for (mi, (_, _, _, _, _, module)) in all_modules.iter().enumerate() {
        for f in &module.functions {
            if let Some(id) = ids.get(&(mi, f.name.clone())) {
                call_maps[mi].insert(f.name.clone(), id.clone());
            }
        }
        for imp in &module.imports {
            if let Some(&tm) = lib_index.get(&imp.lib) {
                if let Some(id) = ids.get(&(tm, imp.name.clone())) {
                    call_maps[mi].insert(imp.alias.clone(), id.clone());
                }
            }
        }
    }
    let mut edges: Vec<MapEdge> = Vec::new();
    let mut edge_index: HashMap<(String, String), usize> = HashMap::new();
    let mut call_sites = 0usize;
    for (mi, (_, _, _, _, _, module)) in all_modules.iter().enumerate() {
        for f in &module.functions {
            let from = match ids.get(&(mi, f.name.clone())) {
                Some(id) => id.clone(),
                None => continue,
            };
            let mut call_exprs = Vec::new();
            crate::calls::collect_call_exprs(&f.body, &mut call_exprs);
            for e in call_exprs {
                if let ExprKind::Call(c) = &e.kind {
                    let Some(to) = call_maps[mi].get(&c.name).cloned() else {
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
                            line: e.line,
                            col: e.col,
                            count: 1,
                        });
                    }
                }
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
    let functions = nodes.len();
    ProgramMap {
        source_sha256: main_src_hash,
        modules,
        nodes,
        edges,
        functions,
        tests: test_count,
        call_sites,
    }
}

pub fn build_map(
    src: &str,
    lib_dir: Option<&std::path::Path>,
    mode: DiagMode,
) -> Result<ProgramMap, Vec<Diagnostic>> {
    let lexed = crate::lexer::lex(src);
    if !lexed.errors.is_empty() {
        let mut errors = lexed.errors;
        sort_diagnostics(&mut errors);
        return Err(errors);
    }
    let (module, mut diags) = crate::parser::parse(&lexed.tokens);
    if !diags.is_empty() {
        sort_diagnostics(&mut diags);
        return Err(diags);
    }
    let program = crate::lel::load_program(module, lib_dir, mode)?;
    Ok(build(&program, src))
}
