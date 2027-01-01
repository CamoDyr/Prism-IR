//! Entry points and report-row collection for v1.0 check/explain.

use std::collections::HashMap;
use std::path::Path;

use crate::diagnostics::{sort_diagnostics, Diagnostic};
use crate::explain::{CapabilityRow, ContractRow, ExplainReport};
use crate::v10::ast::*;
use crate::v10::profile::Profile;

use super::{Checked, Checker, FuncSig};

fn collect_io(expr: &VExpr, seen: &mut [bool; 4]) {
    let (mark, children): (Option<usize>, Vec<&VExpr>) = match &expr.kind {
        VExprKind::ReadFile(x) => (Some(0), vec![x.as_ref()]),
        VExprKind::WriteFile(a, b) => (Some(1), vec![a.as_ref(), b.as_ref()]),
        VExprKind::AppendFile(a, b) => (Some(2), vec![a.as_ref(), b.as_ref()]),
        VExprKind::FileExists(x) => (Some(3), vec![x.as_ref()]),
        VExprKind::Let(bindings, body) => (
            None,
            bindings
                .iter()
                .map(|binding| &binding.init)
                .chain([body.as_ref()])
                .collect(),
        ),
        VExprKind::If(a, b, c) => (None, vec![a.as_ref(), b.as_ref(), c.as_ref()]),
        VExprKind::Bin(_, a, b) | VExprKind::Fold(_, a, b) => (None, vec![a.as_ref(), b.as_ref()]),
        VExprKind::Not(x)
        | VExprKind::Ret(x)
        | VExprKind::Cast(_, x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => (None, vec![x.as_ref()]),
        VExprKind::Call(_, args) => (None, args.iter().collect()),
        VExprKind::Loop(l) => (None, vec![&l.start, &l.end, &l.init, &l.step]),
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            (None, vec![a.as_ref(), b.as_ref(), c.as_ref()])
        }
        VExprKind::Array(items) | VExprKind::ArrayCap(_, items) => (None, items.iter().collect()),
        VExprKind::Lit(_) | VExprKind::Ident(_) => (None, Vec::new()),
    };
    if let Some(index) = mark {
        seen[index] = true;
    }
    for child in children {
        collect_io(child, seen);
    }
}

fn actual_io(f: &VFunc) -> String {
    let mut seen = [false; 4];
    collect_io(&f.body, &mut seen);
    let names: Vec<&str> = seen
        .iter()
        .zip(["read-file", "write-file", "append-file", "file-exists"])
        .filter_map(|(used, name)| used.then_some(name))
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

fn capability_rows(profile: Profile, module: &VModule, origins: &[String]) -> Vec<CapabilityRow> {
    module
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let declared = f.cap.clone().unwrap_or_else(|| "missing".into());
            let valid = matches!(declared.as_str(), "none" | "fs_read" | "fs_write")
                && (!profile.is_sw_gb() || declared == "none");
            let allowed = match declared.as_str() {
                "fs_write" => "read-file, file-exists, write-file, append-file",
                "fs_read" => "read-file, file-exists",
                "none" => "none (pure)",
                _ => "invalid capability",
            };
            CapabilityRow {
                module: origins.get(i).cloned().unwrap_or_else(|| "main".into()),
                function: f.name.clone(),
                declared,
                allowed_io: allowed.into(),
                actual_io: actual_io(f),
                status: if valid { "ok".into() } else { "error".into() },
            }
        })
        .collect()
}

fn contract_rows(module: &VModule, origins: &[String]) -> Vec<ContractRow> {
    let mut rows = Vec::new();
    for (i, f) in module.functions.iter().enumerate() {
        for (kind, list) in [("pre", &f.pres), ("post", &f.posts)] {
            for c in list.iter() {
                rows.push(ContractRow {
                    module: origins.get(i).cloned().unwrap_or_else(|| "main".into()),
                    function: f.name.clone(),
                    kind: kind.into(),
                    expr: c.expr.node.clone(),
                    line: c.line,
                    col: c.col,
                    status: "RUNTIME_CHECKED".into(),
                    static_proven: false,
                    evidence: "checked by v1.0 type/profile analysis".into(),
                    runtime_assert: format!("{} failed for {}", kind, f.name),
                });
            }
        }
    }
    rows
}

pub fn check_source(profile: Profile, src: &str, lib_dir: Option<&Path>) -> Checked {
    let lexed = crate::v10::lex::lex(src);
    let mut diags = lexed.errors;
    let (mut module, origins, libraries) = if diags.is_empty() {
        let (m, mut pd) = crate::v10::parse::parse(&lexed.tokens, profile);
        diags.append(&mut pd);
        crate::v10::lib::merge_libraries(profile, m, lib_dir, &mut diags)
    } else {
        (VModule::empty(), Vec::new(), Vec::new())
    };
    let mut sigs: HashMap<String, FuncSig> = HashMap::new();
    for f in &module.functions {
        let sig = FuncSig {
            name: f.name.clone(),
            params: f.params.iter().map(|p| p.ty.clone()).collect(),
            ret: f.ret.clone(),
            cap: f.cap.clone().unwrap_or_else(|| "none".into()),
            is_imported: false,
            line: f.line,
            col: f.col,
        };
        if sigs.contains_key(&f.name) {
            diags.push(Diagnostic::new(
                "E_DUPLICATE_FN",
                &f.name,
                f.line,
                f.col,
                format!("Duplicate function '{}'", f.name),
                "Use unique function names.",
            ));
        }
        sigs.insert(f.name.clone(), sig);
    }
    let taint = crate::v10::taint::analyze(&module);
    let mut checker = Checker {
        profile,
        sigs,
        diags,
        edges: HashMap::new(),
        current_fn: String::new(),
        current_cap: "none".into(),
        current_ret: Ty::U32,
        in_contract: false,
        taint,
    };
    crate::v10::names::check(&module, &mut checker.diags);
    for f in &mut module.functions {
        checker.check_func(f);
    }
    checker.check_cycles(&module.functions);
    crate::v10::loopcheck::check(&module, &checker.sigs, &checker.edges, &mut checker.diags);
    crate::v10::stack::check(profile, &module, &mut checker.diags);
    let functions = module.functions.len();
    let tests: usize = module.functions.iter().map(|f| f.examples.len()).sum();
    let mut diags = checker.diags;
    sort_diagnostics(&mut diags);
    let ok = diags.is_empty();
    let modules = if functions == 0 && !ok {
        0
    } else {
        1 + libraries.len()
    };
    let rules = crate::v10::rules::trace(
        profile,
        ok,
        diags.len(),
        (modules, functions, tests),
        None,
        None,
    );
    let capabilities = capability_rows(profile, &module, &origins);
    let contracts = contract_rows(&module, &origins);
    Checked {
        profile,
        module,
        modules,
        origins,
        libraries,
        functions,
        tests,
        rules,
        capabilities,
        contracts,
        diagnostics: diags,
    }
}

pub fn explain_source(profile: Profile, src: &str, lib_dir: Option<&Path>) -> ExplainReport {
    let target = if profile.is_sw_gb() {
        "rust-nostd"
    } else {
        "rust"
    };
    explain_source_with_target(profile, src, lib_dir, target)
}

pub fn explain_source_with_target(
    profile: Profile,
    src: &str,
    lib_dir: Option<&Path>,
    target: &str,
) -> ExplainReport {
    let target = match (profile.is_sw_gb(), target) {
        (true, "rust-nostd") => "rust-nostd",
        (false, "python") if !profile.is_v09() => "python",
        (true, _) => "rust-nostd",
        _ => "rust",
    };
    let checked = check_source(profile, src, lib_dir);
    let ok = checked.diagnostics.is_empty();
    let (code, manifest, rules) = if ok {
        let code = if target == "python" {
            crate::v10::cg::py::generate(&checked.module)
        } else {
            crate::v10::cg::rust::generate(profile, &checked.module)
        };
        let manifest = crate::manifest::build_v10_manifest(
            (profile.as_str(), target),
            src,
            &code,
            &checked.module,
            &checked.origins,
            &checked.libraries,
            checked.tests,
        );
        let rules = crate::v10::rules::trace(
            profile,
            true,
            0,
            (checked.modules, checked.functions, checked.tests),
            Some(&code),
            Some(&manifest),
        );
        (code, manifest, rules)
    } else {
        (String::new(), String::new(), checked.rules)
    };
    let code_sha256 = if ok {
        crate::sha256::sha256_hex(code.as_bytes())
    } else {
        String::new()
    };
    ExplainReport {
        ok,
        source_sha256: crate::sha256::sha256_hex(src.as_bytes()),
        modules: checked.modules,
        functions: checked.functions,
        tests: checked.tests,
        capabilities: checked.capabilities,
        contracts: checked.contracts,
        rules,
        diagnostics: checked.diagnostics,
        profile: profile.as_str().into(),
        target: target.into(),
        rust_sha256: if target == "python" {
            String::new()
        } else {
            code_sha256.clone()
        },
        code_sha256,
        manifest_sha256: if ok {
            crate::sha256::sha256_hex(manifest.as_bytes())
        } else {
            String::new()
        },
    }
}
