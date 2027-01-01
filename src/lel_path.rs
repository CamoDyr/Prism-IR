//! Strict library-directory canonicalization and safe import path resolution.

use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::Diagnostic;

pub fn io_diag(node: &str, msg: String, hint: &str) -> Diagnostic {
    Diagnostic::new("E_LIB_IO", node, 1, 1, msg, hint)
}

pub fn canonical_lib_dir(dir: &Path) -> Result<PathBuf, Diagnostic> {
    let node = "--lib-dir";
    let meta = fs::metadata(dir).map_err(|e| {
        io_diag(
            node,
            format!("Cannot access library directory '{}': {}", dir.display(), e),
            "Pass an existing directory with --lib-dir <dir>.",
        )
    })?;
    if !meta.is_dir() {
        return Err(io_diag(
            node,
            format!("Library path '{}' is not a directory", dir.display()),
            "Pass a directory with --lib-dir <dir>.",
        ));
    }
    let canon = fs::canonicalize(dir).map_err(|e| {
        io_diag(
            node,
            format!(
                "Cannot canonicalize library directory '{}': {}",
                dir.display(),
                e
            ),
            "Check permissions and the --lib-dir path.",
        )
    })?;
    if !canon.is_dir() {
        return Err(io_diag(
            node,
            format!(
                "Canonical library path '{}' is not a directory",
                canon.display()
            ),
            "Pass a directory with --lib-dir <dir>.",
        ));
    }
    Ok(canon)
}

/// Library names are simple identifiers; separators, dots, and traversal are rejected.
pub fn validate_lib_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err("library name must be a non-empty identifier up to 64 characters".into());
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(format!(
            "invalid library name '{}': use [A-Za-z_][A-Za-z0-9_]*",
            name
        ));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!(
            "invalid library name '{}': path separators, '..', and punctuation are forbidden",
            name
        ));
    }
    if name == "tests" {
        return Err("library name 'tests' is reserved for generated example tests".into());
    }
    Ok(())
}

pub fn resolve_library_file(
    canon_dir: &Path,
    name: &str,
    line: usize,
    col: usize,
    node: &str,
) -> Result<PathBuf, Diagnostic> {
    if let Err(msg) = validate_lib_name(name) {
        return Err(Diagnostic::new(
            "E_IMPORT",
            node,
            line,
            col,
            msg,
            "Use a simple library name such as \"math\"; keep files inside --lib-dir.",
        ));
    }
    let candidate = canon_dir.join(format!("{}.prism", name));
    let canon = fs::canonicalize(&candidate).map_err(|e| {
        Diagnostic::new(
            "E_LIB_IO",
            node,
            line,
            col,
            format!(
                "Library '{}' could not be resolved under --lib-dir: {}",
                name, e
            ),
            "Check that <lib-dir>/<name>.prism exists and is readable.",
        )
    })?;
    if !canon.starts_with(canon_dir) {
        return Err(Diagnostic::new(
            "E_IMPORT",
            node,
            line,
            col,
            format!(
                "Library '{}' resolves outside --lib-dir (escaping symlink rejected)",
                name
            ),
            "Keep library files inside --lib-dir and remove symlinks that point outside it.",
        ));
    }
    if !canon.is_file() {
        return Err(Diagnostic::new(
            "E_LIB_IO",
            node,
            line,
            col,
            format!("Library '{}' is not a regular file", name),
            "Place <name>.prism as a regular file inside --lib-dir.",
        ));
    }
    Ok(canon)
}

pub fn read_lib_source(
    path: &Path,
    line: usize,
    col: usize,
    node: &str,
) -> Result<String, Diagnostic> {
    let bytes = fs::read(path).map_err(|e| {
        Diagnostic::new(
            "E_LIB_IO",
            node,
            line,
            col,
            format!("Failed to read library file '{}': {}", path.display(), e),
            "Check that the library file is readable UTF-8 text.",
        )
    })?;
    String::from_utf8(bytes).map_err(|_| {
        Diagnostic::new(
            "E_LIB_IO",
            node,
            line,
            col,
            format!("Library file '{}' is not valid UTF-8", path.display()),
            "Save library files with UTF-8 encoding.",
        )
    })
}
