//! Token-efficient LEL library catalog for LLM prompts.

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Func, Type};
use crate::diagnostics::{sort_diagnostics, Diagnostic};
use crate::lel::validate_lib_decl;
use crate::lel_path::{canonical_lib_dir, io_diag, read_lib_source};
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
    f.caps
        .first()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "none".to_string())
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
        if path.extension().and_then(|s| s.to_str()) != Some("prism") {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "library".to_string());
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
        if canon.is_file() {
            files.push(canon);
        }
    }
    files.sort();
    Ok(files)
}

fn catalog_one(path: &Path) -> Result<CatalogLib, Vec<Diagnostic>> {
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
    validate_lib_decl(&module, &mut diags);
    if !diags.is_empty() {
        sort_diagnostics(&mut diags);
        return Err(diags);
    }
    let mut fns = Vec::new();
    for ex in &declared.exports {
        if let Some(f) = module.functions.iter().find(|f| &f.name == ex) {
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
    }
    fns.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(CatalogLib {
        name: declared.name,
        file,
        fns,
    })
}

fn render_catalog(libs: &[CatalogLib], compact: bool) -> String {
    let mut out = String::new();
    if compact {
        for lib in libs {
            let fns: Vec<String> = lib
                .fns
                .iter()
                .map(|f| {
                    let params = f
                        .params
                        .iter()
                        .map(|(_, t)| t.as_str())
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("{}({})->{}[{}]", f.name, params, f.ret.as_str(), f.cap)
                })
                .collect();
            out.push_str(&format!("{}: {}\n", lib.name, fns.join(", ")));
        }
    } else {
        for lib in libs {
            out.push_str(&format!("[{}]\n", lib.name));
            for f in &lib.fns {
                let params = f
                    .params
                    .iter()
                    .map(|(n, t)| format!("{}: {}", n, t.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "  fn {}({}) -> {} | cap {} | pre {} post {} examples {}\n",
                    f.name,
                    params,
                    f.ret.as_str(),
                    f.cap,
                    f.pres,
                    f.posts,
                    f.examples
                ));
            }
        }
    }
    out
}

pub fn catalog(lib_dir: &Path, compact: bool) -> Result<String, Vec<Diagnostic>> {
    let dir = canonical_lib_dir(lib_dir).map_err(|d| vec![d])?;
    let files = list_prism_files(&dir)?;
    let mut libs = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for path in files {
        let lib = catalog_one(&path)?;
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
