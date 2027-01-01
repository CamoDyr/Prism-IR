//! Deterministic verification report ("X-ray") for `prism explain` / `prism audit --trace`.

use crate::ast::*;
use crate::diagnostics::{sort_diagnostics, DiagMode, Diagnostic};
use crate::proof;
use crate::rules::{self, RuleTrace};

pub struct CapabilityRow {
    pub module: String,
    pub function: String,
    pub declared: String,
    pub allowed_io: String,
    pub actual_io: String,
    pub status: String,
}

pub struct ContractRow {
    pub module: String,
    pub function: String,
    pub kind: String,
    pub expr: String,
    pub line: usize,
    pub col: usize,
    pub status: String,
    pub static_proven: bool,
    pub evidence: String,
    pub runtime_assert: String,
}

pub struct ExplainReport {
    pub ok: bool,
    pub source_sha256: String,
    pub modules: usize,
    pub functions: usize,
    pub tests: usize,
    pub capabilities: Vec<CapabilityRow>,
    pub contracts: Vec<ContractRow>,
    pub rules: Vec<RuleTrace>,
    pub diagnostics: Vec<Diagnostic>,
    pub profile: String,
    pub target: String,
    pub code_sha256: String,
    pub rust_sha256: String,
    pub manifest_sha256: String,
}

fn allowed_io(cap: &str) -> &'static str {
    match cap {
        "fs_write" => "read-file, file-exists, write-file, append-file",
        "fs_read" => "read-file, file-exists",
        _ => "none (pure)",
    }
}

fn collect_forms(e: &Expr, seen: &mut [bool; 4]) {
    match &e.kind {
        ExprKind::ReadFile(x) => {
            seen[0] = true;
            collect_forms(x, seen);
        }
        ExprKind::WriteFile(a, b) => {
            seen[1] = true;
            collect_forms(a, seen);
            collect_forms(b, seen);
        }
        ExprKind::AppendFile(a, b) => {
            seen[2] = true;
            collect_forms(a, seen);
            collect_forms(b, seen);
        }
        ExprKind::FileExists(x) => {
            seen[3] = true;
            collect_forms(x, seen);
        }
        ExprKind::Not(x) | ExprKind::ToF64(x) | ExprKind::Ret(x) => collect_forms(x, seen),
        ExprKind::Binary(_, l, r) => {
            collect_forms(l, seen);
            collect_forms(r, seen);
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                collect_forms(&b.init, seen);
            }
            collect_forms(body, seen);
        }
        ExprKind::If(c, t, el) => {
            collect_forms(c, seen);
            collect_forms(t, seen);
            collect_forms(el, seen);
        }
        ExprKind::Call(c) => {
            for a in &c.args {
                collect_forms(a, seen);
            }
        }
        ExprKind::Loop(l) => {
            collect_forms(&l.start, seen);
            collect_forms(&l.end, seen);
            collect_forms(&l.init, seen);
            collect_forms(&l.step, seen);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}

fn actual_io(f: &Func) -> String {
    let mut seen = [false; 4];
    collect_forms(&f.body, &mut seen);
    let mut names = Vec::new();
    for (used, name) in seen
        .iter()
        .zip(["read-file", "write-file", "append-file", "file-exists"])
    {
        if *used {
            names.push(name);
        }
    }
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}

fn collect_module(
    module_name: &str,
    module: &Module,
    caps: &mut Vec<CapabilityRow>,
    contracts: &mut Vec<ContractRow>,
) -> usize {
    for f in &module.functions {
        let cap = f.caps.first().map(|c| c.name.as_str()).unwrap_or("none");
        caps.push(CapabilityRow {
            module: module_name.to_string(),
            function: f.name.clone(),
            declared: cap.to_string(),
            allowed_io: allowed_io(cap).to_string(),
            actual_io: actual_io(f),
            status: "ok".to_string(),
        });
        for c in &f.pres {
            let (proven, evidence) =
                proof::prove_contract(&c.expr, "Precondition", &f.params, f.ret, &[]);
            contracts.push(ContractRow {
                module: module_name.to_string(),
                function: f.name.clone(),
                kind: "pre".to_string(),
                expr: c.expr.canon.clone(),
                line: c.line,
                col: c.col,
                status: if proven {
                    "STATIC_PROVEN"
                } else {
                    "RUNTIME_CHECKED"
                }
                .to_string(),
                static_proven: proven,
                evidence,
                runtime_assert: format!("Precondition failed: {}", c.expr.canon),
            });
        }
        for c in &f.posts {
            let (proven, evidence) =
                proof::prove_contract(&c.expr, "Postcondition", &f.params, f.ret, &f.pres);
            contracts.push(ContractRow {
                module: module_name.to_string(),
                function: f.name.clone(),
                kind: "post".to_string(),
                expr: c.expr.canon.clone(),
                line: c.line,
                col: c.col,
                status: if proven {
                    "STATIC_PROVEN"
                } else {
                    "RUNTIME_CHECKED"
                }
                .to_string(),
                static_proven: proven,
                evidence,
                runtime_assert: format!("Postcondition failed: {}", c.expr.canon),
            });
        }
    }
    module.functions.iter().map(|f| f.examples.len()).sum()
}

fn error_report(src: &str, mut diagnostics: Vec<Diagnostic>) -> ExplainReport {
    sort_diagnostics(&mut diagnostics);
    let n = diagnostics.len();
    ExplainReport {
        ok: false,
        source_sha256: crate::sha256::sha256_hex(src.as_bytes()),
        modules: 0,
        functions: 0,
        tests: 0,
        capabilities: Vec::new(),
        contracts: Vec::new(),
        rules: rules::trace(false, n, 0, 0, 0, "", ""),
        diagnostics,
        profile: "v09".into(),
        target: "rust".into(),
        code_sha256: String::new(),
        rust_sha256: String::new(),
        manifest_sha256: String::new(),
    }
}

pub fn explain_source_with_mode(
    src: &str,
    lib_dir: Option<&std::path::Path>,
    mode: DiagMode,
) -> ExplainReport {
    let lexed = crate::lexer::lex(src);
    if !lexed.errors.is_empty() {
        return error_report(src, lexed.errors);
    }
    let (module, diags) = crate::parser::parse(&lexed.tokens);
    if !diags.is_empty() {
        return error_report(src, diags);
    }
    let mut program = match crate::lel::load_program(module, lib_dir, mode) {
        Ok(p) => p,
        Err(errs) => return error_report(src, errs),
    };
    let mut caps = Vec::new();
    let mut contracts = Vec::new();
    let mut tests = collect_module("main", &program.main, &mut caps, &mut contracts);
    let module_count = 1 + program.libs.len();
    for lib in &program.libs {
        tests += collect_module(&lib.name, &lib.module, &mut caps, &mut contracts);
    }
    let functions: usize = program.main.functions.len()
        + program
            .libs
            .iter()
            .map(|l| l.module.functions.len())
            .sum::<usize>();
    crate::lel_rewrite::rewrite_import_calls(&mut program.main);
    for lib in &mut program.libs {
        crate::lel_rewrite::rewrite_import_calls(&mut lib.module);
    }
    let rust = crate::codegen_program::generate_program(&program);
    let manifest = crate::manifest::build_manifest(src, &rust, &program.main, &program.libs);
    let rule_trace = rules::trace(true, 0, module_count, functions, tests, &rust, &manifest);
    ExplainReport {
        ok: true,
        source_sha256: crate::sha256::sha256_hex(src.as_bytes()),
        modules: module_count,
        functions,
        tests,
        capabilities: caps,
        contracts,
        rules: rule_trace,
        diagnostics: Vec::new(),
        profile: "v09".into(),
        target: "rust".into(),
        code_sha256: crate::sha256::sha256_hex(rust.as_bytes()),
        rust_sha256: crate::sha256::sha256_hex(rust.as_bytes()),
        manifest_sha256: crate::sha256::sha256_hex(manifest.as_bytes()),
    }
}

pub fn render_json(r: &ExplainReport) -> String {
    crate::explain_render::render_json(r)
}

pub fn render_markdown(r: &ExplainReport) -> String {
    crate::explain_render::render_markdown(r)
}
