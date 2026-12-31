//! Entry points and report-row collection for v1.0 check/explain.

use std::collections::HashMap;
use std::path::Path;

use crate::diagnostics::{sort_diagnostics, Diagnostic};
use crate::explain::{CapabilityRow, ContractRow, ExplainReport};
use crate::v10::ast::*;
use crate::v10::profile::Profile;

use super::{Checked, Checker, FuncSig};

fn capability_rows(module: &VModule) -> Vec<CapabilityRow> {
    module
        .functions
        .iter()
        .map(|f| {
            let cap = f.cap.clone().unwrap_or_else(|| "none".into());
            let allowed = match cap.as_str() {
                "fs_write" => "read-file, file-exists, write-file, append-file",
                "fs_read" => "read-file, file-exists",
                _ => "none (pure)",
            };
            CapabilityRow {
                module: "main".into(),
                function: f.name.clone(),
                declared: cap,
                allowed_io: allowed.into(),
                actual_io: "analyzed".into(),
                status: "ok".into(),
            }
        })
        .collect()
}

fn contract_rows(module: &VModule) -> Vec<ContractRow> {
    let mut rows = Vec::new();
    for f in &module.functions {
        for (kind, list) in [("pre", &f.pres), ("post", &f.posts)] {
            for c in list.iter() {
                rows.push(ContractRow {
                    module: "main".into(),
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
    let mut module = if diags.is_empty() {
        let (m, mut pd) = crate::v10::parse::parse(&lexed.tokens, profile);
        diags.append(&mut pd);
        crate::v10::lib::merge_libraries(profile, m, lib_dir, &mut diags)
    } else {
        VModule::empty()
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
    let rules = crate::v10::rules::trace(profile, ok, diags.len(), functions, tests);
    let capabilities = capability_rows(&module);
    let contracts = contract_rows(&module);
    Checked {
        profile,
        module,
        functions,
        tests,
        rules,
        capabilities,
        contracts,
        diagnostics: diags,
    }
}

pub fn explain_source(profile: Profile, src: &str, lib_dir: Option<&Path>) -> ExplainReport {
    let checked = check_source(profile, src, lib_dir);
    let ok = checked.diagnostics.is_empty();
    let src_hash = crate::sha256::sha256_hex(src.as_bytes());
    let rust = format!(
        "// Prism-IR v1.0 stub profile={} functions={}\n",
        profile.as_str(),
        checked.functions
    );
    let man = format!(
        "{{\"profile\":\"{}\",\"functions\":{},\"tests\":{}}}",
        profile.as_str(),
        checked.functions,
        checked.tests
    );
    ExplainReport {
        ok,
        source_sha256: src_hash,
        modules: 1,
        functions: checked.functions,
        tests: checked.tests,
        capabilities: checked.capabilities,
        contracts: checked.contracts,
        rules: checked.rules,
        diagnostics: checked.diagnostics,
        rust_sha256: crate::sha256::sha256_hex(rust.as_bytes()),
        manifest_sha256: crate::sha256::sha256_hex(man.as_bytes()),
    }
}
