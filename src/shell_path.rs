//! Sandbox-relative path resolution for `prism shell` and `prism-mcp`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::fs_identity;
use crate::shell_fs::is_protected_path_abs;

fn diag(code: &str, node: &str, message: impl Into<String>, hint: &str) -> Diagnostic {
    Diagnostic::new(code, node, 1, 1, message, hint)
}

fn protected_diag(rel: &str) -> Diagnostic {
    diag(
        "E_PROTECTED_PATH",
        rel,
        format!("Refusing to access protected path '{}'", rel),
        "Cargo.toml, package.json, .env*, *.pem, .ssh, .git, prism-tools.json and internal state directories are protected.",
    )
}

/// Resolve a sandbox-relative path strictly inside a verified sandbox root.
pub fn resolve_sandbox_path(root: &Path, rel: &str) -> Result<PathBuf, Diagnostic> {
    let path_diag = |msg: &str| {
        diag(
            "E_SANDBOX",
            rel,
            format!("Shell path '{}' rejected: {}", rel, msg),
            "Use sandbox-relative paths like notes/a.txt without '..', absolute paths, backslashes, ':' or reparse points.",
        )
    };
    if rel.is_empty()
        || rel.len() > 1024
        || rel.contains('\0')
        || rel.contains('\n')
        || rel.contains('\r')
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains(':')
        || rel.ends_with('/')
    {
        return Err(path_diag("invalid path characters"));
    }
    if is_protected_path_abs(Path::new(rel)) {
        return Err(protected_diag(rel));
    }
    let mut clean = PathBuf::new();
    for part in rel.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || fs_identity::is_reserved_device_name(part)
        {
            return Err(path_diag("unsafe path component"));
        }
        clean.push(part);
    }
    let candidate = root.join(&clean);
    let mut probe = root.to_path_buf();
    for part in &clean {
        probe.push(part);
        if fs_identity::is_reparse_point(&probe) {
            return Err(path_diag("symlink/junction reparse point"));
        }
    }
    let mut ancestor = candidate.as_path();
    while fs::symlink_metadata(ancestor).is_err() {
        ancestor = match ancestor.parent() {
            Some(parent) => parent,
            None => return Err(path_diag("no accessible ancestor")),
        };
    }
    let real = fs::canonicalize(ancestor).map_err(|_| path_diag("cannot canonicalize"))?;
    if !real.starts_with(root) {
        return Err(path_diag("escapes the sandbox root"));
    }
    // Protected checks are root-relative: a legitimate ancestor directory
    // above the sandbox (for example `.config`) must not block every path.
    if real
        .strip_prefix(root)
        .map(is_protected_path_abs)
        .unwrap_or(false)
    {
        return Err(protected_diag(rel));
    }
    if fs::symlink_metadata(&candidate).is_ok() {
        let target =
            fs::canonicalize(&candidate).map_err(|_| path_diag("cannot canonicalize target"))?;
        if !target.starts_with(root) {
            return Err(path_diag("target escapes the sandbox root"));
        }
        if target
            .strip_prefix(root)
            .map(is_protected_path_abs)
            .unwrap_or(false)
        {
            return Err(protected_diag(rel));
        }
        return Ok(target);
    }
    // Rebuild the not-yet-existing target from the canonical ancestor (long-name,
    // real-case parent) so snapshot keys for aliases and 8.3 names stay identical.
    let suffix = candidate.strip_prefix(ancestor).unwrap_or(Path::new(""));
    let resolved = real.join(suffix);
    if resolved
        .strip_prefix(root)
        .map(is_protected_path_abs)
        .unwrap_or(false)
    {
        return Err(protected_diag(rel));
    }
    Ok(resolved)
}
