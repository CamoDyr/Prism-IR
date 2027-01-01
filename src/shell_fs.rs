//! Filesystem primitives shared by `prism shell` state and step execution.

use std::fs;
use std::io::Write;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::backup;
use crate::diagnostics::Diagnostic;
use crate::fs_identity;
use crate::shell_path::resolve_sandbox_path;

pub const MAX_FILE_BYTES: usize = 1_048_576;
pub const MAX_SESSION_WRITE_BYTES: u64 = 5_242_880;
pub const MAX_UNDO_BYTES: u64 = 5_242_880;

static SHELL_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Reject hardlinked files on every platform using the compiler's file identity API
/// (Unix `nlink`, Windows `GetFileInformationByHandle` link count; no new unsafe).
pub fn reject_hardlink(path: &Path) -> Result<(), &'static str> {
    match crate::fs_identity::file_id(path) {
        Ok(id) if id.links > 1 => Err("hardlinked file rejected"),
        _ => Ok(()),
    }
}

fn protected_component(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == ".git"
        || lower == ".ssh"
        || lower == ".aws"
        || lower == ".azure"
        || lower == ".cargo"
        || lower == ".config"
        || lower == ".gnupg"
        || lower == ".kube"
        || lower == ".prism_backup"
        || lower == ".prism_mcp"
        || lower == "cargo.toml"
        || lower == "package.json"
        || lower == "prism-tools.json"
        || lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
}

pub(crate) fn is_protected_path_abs(path: &Path) -> bool {
    backup::is_protected_path(path)
        || path.components().any(|comp| match comp {
            Component::Normal(name) => protected_component(&name.to_string_lossy()),
            _ => false,
        })
}

/// Read a sandbox-relative `.prism` source file for `prism_run` (verified sandbox only).
pub fn read_sandbox_source(root: &Path, rel: &str) -> Result<String, Diagnostic> {
    let fail =
        |code: &str, message: String, hint: &str| Diagnostic::new(code, rel, 1, 1, message, hint);
    if !rel.to_ascii_lowercase().ends_with(".prism") {
        return Err(fail(
            "E_SANDBOX",
            format!("prism_run file '{}' must be a .prism module", rel),
            "Pass a sandbox-relative .prism path such as module.prism.",
        ));
    }
    let path = resolve_sandbox_path(root, rel)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| {
        fail(
            "E_IO",
            format!("Cannot read '{}'", rel),
            "Write the module first with prism_shell_step write-file/append-file.",
        )
    })?;
    if !meta.is_file() || fs_identity::is_reparse_point(&path) {
        return Err(fail(
            "E_IO",
            format!("'{}' is not a regular file", rel),
            "Use a regular .prism module file inside the sandbox.",
        ));
    }
    if let Err(reason) = reject_hardlink(&path) {
        return Err(fail(
            "E_SANDBOX",
            reason.to_string(),
            "Use a regular .prism module file inside the sandbox.",
        ));
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(fail(
            "E_READ_LIMIT",
            format!("File '{}' exceeds the 1 MiB read limit", rel),
            "Keep the module file at most 1 MiB.",
        ));
    }
    fs::read_to_string(&path).map_err(|_| {
        fail(
            "E_IO",
            format!("Cannot read '{}' as UTF-8", rel),
            "Save the module as UTF-8 text.",
        )
    })
}

/// Atomic temp+rename write used by shell steps and session undo (no unsafe).
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent")
    })?;
    let mut created = Vec::new();
    let mut probe = parent;
    while !probe.exists() {
        created.push(probe.to_path_buf());
        match probe.parent() {
            Some(next) => probe = next,
            None => break,
        }
    }
    if let Err(e) = fs::create_dir_all(parent) {
        for dir in &created {
            let _ = fs::remove_dir(dir);
        }
        return Err(e);
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "out".to_string());
    for _ in 0..64 {
        let seq = SHELL_TMP_SEQ.fetch_add(1, Ordering::SeqCst);
        let tmp = parent.join(format!(
            ".prism_shell_tmp_{}_{}_{}",
            std::process::id(),
            seq,
            name
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                let mut result = file.write_all(bytes);
                drop(file);
                if result.is_ok() {
                    result = fs::rename(&tmp, path);
                }
                if result.is_err() {
                    let _ = fs::remove_file(&tmp);
                    for dir in &created {
                        let _ = fs::remove_dir(dir);
                    }
                }
                return result;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                for dir in &created {
                    let _ = fs::remove_dir(dir);
                }
                return Err(e);
            }
        }
    }
    for dir in &created {
        let _ = fs::remove_dir(dir);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "temporary file collision limit reached",
    ))
}
