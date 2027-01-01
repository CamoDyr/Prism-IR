//! Token-efficient LEL library catalog for LLM prompts.

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Func, Type};
use crate::diagnostics::{sort_diagnostics, DiagMode, Diagnostic};
use crate::fs_identity::file_id;
use crate::lel_path::{canonical_lib_dir, io_diag, read_lib_source, validate_lib_name};
use crate::lexer;
use crate::parser;

#[derive(Clone, Debug)]
struct CatalogFn {
    name: String,
    params: Vec<(String, Type)>,
    ret: Type,
    cap: String,
    pres: usize,
    posts: usize,
    examples: usize,
}

#[derive(Clone, Debug)]
struct CatalogLib {
    name: String,
    file: String,
    fns: Vec<CatalogFn>,
}

fn cap_of(f: &Func) -> String {
    match f.caps.as_slice() {
        [cap] => cap.name.clone(),
        _ => "invalid".to_string(),
    }
}

fn list_prism_files(dir: &Path) -> Result<Vec<PathBuf>, Vec<Diagnostic>> {
    let rd = fs::read_dir(dir).map_err(|e| {
        vec![io_diag(
            "--lib-dir",
            format!("Cannot list library directory '{}': {}", dir.display(), e),
            "Check --lib-dir permissions.",
        )]
    })?;
    let mut files = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| {
            vec![io_diag(
                "--lib-dir",
                format!("Cannot read directory entry in '{}': {}", dir.display(), e),
                "Check --lib-dir permissions.",
            )]
        })?;
        let path = entry.path();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case("prism") {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "library".to_string());
        if ext != "prism" {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &name,
                1,
                1,
                format!(
                    "Catalog entry '{}' must use the lowercase .prism extension",
                    name
                ),
                "Rename the library file to use the lowercase .prism extension.",
            )]);
        }
        let meta = fs::symlink_metadata(&path).map_err(|e| {
            vec![io_diag(
                &name,
                format!("Cannot inspect catalog entry '{}': {}", path.display(), e),
                "Remove broken entries from --lib-dir.",
            )]
        })?;
        if !meta.is_file() {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &name,
                1,
                1,
                format!("Catalog entry '{}' is not a regular file", name),
                "Copy library files into --lib-dir as regular files; directories, links and devices are invalid catalog entries.",
            )]);
        }
        let canon = fs::canonicalize(&path).map_err(|e| {
            vec![io_diag(
                &name,
                format!("Cannot resolve catalog file '{}': {}", path.display(), e),
                "Remove broken symlinks from --lib-dir.",
            )]
        })?;
        if !canon.starts_with(dir) {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &name,
                1,
                1,
                format!("Catalog file '{}' resolves outside --lib-dir", name),
                "Keep library files inside --lib-dir and remove escaping symlinks.",
            )]);
        }
        if file_id(&canon).map(|id| id.links > 1).unwrap_or(true) {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &name,
                1,
                1,
                format!("Catalog file '{}' must not be hardlinked", name),
                "Copy library files into --lib-dir as regular files with one link.",
            )]);
        }
        files.push(canon);
    }
    files.sort();
    Ok(files)
}

fn catalog_one(path: &Path, dir: &Path) -> Result<CatalogLib, Vec<Diagnostic>> {
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "library".to_string());
    let src = read_lib_source(path, 1, 1, &file).map_err(|d| vec![d])?;
    let lexed = lexer::lex(&src);
    if !lexed.errors.is_empty() {
        return Err(lexed.errors);
    }
    let (module, mut diags) = parser::parse(&lexed.tokens);
    if !diags.is_empty() {
        sort_diagnostics(&mut diags);
        return Err(diags);
    }
    let declared = match &module.lib {
        Some(d) => d.clone(),
        None => {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &file,
                1,
                1,
                format!("Catalog file '{}' has no (lib ...) declaration", file),
                "Add (lib <name> (export ...)) at the top of the library file.",
            )])
        }
    };
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if declared.name != stem {
        return Err(vec![Diagnostic::new(
            "E_IMPORT",
            &file,
            declared.line,
            declared.col,
            format!(
                "Catalog file '{}' declares (lib {}) but its filename stem is '{}'",
                file, declared.name, stem
            ),
            "Make the library name match its filename stem.",
        )]);
    }
    if let Err(msg) = validate_lib_name(&declared.name) {
        return Err(vec![Diagnostic::new(
            "E_IMPORT",
            &file,
            declared.line,
            declared.col,
            msg,
            "Use a simple library name such as \"math\".",
        )]);
    }
    if declared.exports.is_empty() {
        return Err(vec![Diagnostic::new(
            "E_IMPORT",
            &file,
            declared.line,
            declared.col,
            format!("Catalog library '{}' exports no functions", declared.name),
            "Add at least one function to (export ...).",
        )]);
    }
    let program = crate::lel::load_program(module, Some(dir), DiagMode::Full)?;
    let module = program.main;
    let mut fns = Vec::new();
    for ex in &declared.exports {
        let Some(f) = module.functions.iter().find(|f| &f.name == ex) else {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &file,
                declared.line,
                declared.col,
                format!(
                    "Exported function '{}' is not defined in library '{}'",
                    ex, declared.name
                ),
                "Add the function or remove it from (export ...).",
            )]);
        };
        fns.push(CatalogFn {
            name: f.name.clone(),
            params: f.params.iter().map(|p| (p.name.clone(), p.ty)).collect(),
            ret: f.ret,
            cap: cap_of(f),
            pres: f.pres.len(),
            posts: f.posts.len(),
            examples: f.examples.len(),
        });
    }
    fns.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(CatalogLib {
        name: declared.name,
        file,
        fns,
    })
}

#[path = "catalog_render.rs"]
mod catalog_render;
use catalog_render::render_catalog;

pub fn catalog(lib_dir: &Path, compact: bool) -> Result<String, Vec<Diagnostic>> {
    let dir = canonical_lib_dir(lib_dir).map_err(|d| vec![d])?;
    let files = list_prism_files(&dir)?;
    let mut libs = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for path in files {
        let lib = catalog_one(&path, &dir)?;
        if !seen.insert(lib.name.clone()) {
            return Err(vec![Diagnostic::new(
                "E_IMPORT",
                &lib.file,
                1,
                1,
                format!("Duplicate library name '{}' in --lib-dir", lib.name),
                "Each library file must declare a unique (lib <name> ...).",
            )]);
        }
        libs.push(lib);
    }
    libs.sort_by(|a, b| a.name.cmp(&b.name));
    let out = render_catalog(&libs, compact);
    if out.is_empty() {
        return Err(vec![Diagnostic::new(
            "E_LIB_IO",
            "--lib-dir",
            1,
            1,
            format!("No .prism libraries found in '{}'", dir.display()),
            "Add library files or pass the correct --lib-dir path.",
        )]);
    }
    Ok(out)
}
