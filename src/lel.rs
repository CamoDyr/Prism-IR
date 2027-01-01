//! Library Embedding Layer: safe library loading, imports, and cross-module checks.

use std::collections::HashSet;
use std::path::Path;

use crate::ast::Module;
use crate::diagnostics::{sort_diagnostics, DiagMode, Diagnostic};

use super::lel_check::check_program;
use super::lel_loader::Loader;
use super::lel_path::canonical_lib_dir;

#[derive(Clone, Debug)]
pub struct LoadedLib {
    pub name: String,
    pub file_name: String,
    pub source_sha256: String,
    pub module: Module,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub main: Module,
    pub libs: Vec<LoadedLib>,
}

pub(crate) fn validate_lib_decl(module: &Module, diags: &mut Vec<Diagnostic>) {
    let Some(lib) = &module.lib else {
        return;
    };
    let names: HashSet<&str> = module.functions.iter().map(|f| f.name.as_str()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    for ex in &lib.exports {
        if !seen.insert(ex.as_str()) {
            diags.push(Diagnostic::new(
                "E_IMPORT",
                ex,
                lib.line,
                lib.col,
                format!("Duplicate export '{}' in library '{}'", ex, lib.name),
                "List each exported function once in (export ...).",
            ));
            continue;
        }
        if !names.contains(ex.as_str()) {
            diags.push(Diagnostic::new(
                "E_IMPORT",
                ex,
                lib.line,
                lib.col,
                format!(
                    "Exported function '{}' is not defined in library '{}'",
                    ex, lib.name
                ),
                "Add the function or remove it from (export ...).",
            ));
        }
    }
}

fn finish_err(mut diags: Vec<Diagnostic>) -> Result<Program, Vec<Diagnostic>> {
    sort_diagnostics(&mut diags);
    Err(diags)
}

pub fn load_program(
    mut main: Module,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<Program, Vec<Diagnostic>> {
    let dir = if let Some(d) = lib_dir {
        match canonical_lib_dir(d) {
            Ok(p) => Some(p),
            Err(diag) => return Err(vec![diag]),
        }
    } else {
        None
    };
    if dir.is_none() && !main.uses.is_empty() {
        let u = &main.uses[0];
        return Err(vec![Diagnostic::new(
            "E_LIB_IO",
            &u.node,
            u.line,
            u.col,
            "--lib-dir is required when module contains (use ...)",
            "Pass --lib-dir <dir> to prism check/build.",
        )]);
    }
    let mut pre = Vec::new();
    validate_lib_decl(&main, &mut pre);
    if !pre.is_empty() {
        return finish_err(pre);
    }
    let mut loader = Loader::new(dir, mode);
    let mut main_diags = Vec::new();
    loader.resolve_uses(&mut main, &mut main_diags);
    loader.diags.append(&mut main_diags);
    if !loader.diags.is_empty() {
        return finish_err(loader.diags);
    }
    let mut libs = loader.libs;
    let index = loader.index;
    libs.sort_by(|a, b| a.name.cmp(&b.name));
    let mut program = Program { main, libs };
    if let Err(d) = check_program(&mut program, Some(&index), mode) {
        return finish_err(d);
    }
    Ok(program)
}
