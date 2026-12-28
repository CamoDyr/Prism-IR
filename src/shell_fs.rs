//! Filesystem primitives shared by `prism shell` state and step execution.

use std::fs;
use std::io::Write;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::backup;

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
        || lower == ".prism_backup"
        || lower == ".prism_mcp"
        || lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".pem")
}

pub(crate) fn is_protected_path_abs(path: &Path) -> bool {
    backup::is_protected_path(path)
        || path.components().any(|comp| match comp {
            Component::Normal(name) => protected_component(&name.to_string_lossy()),
            _ => false,
        })
}

/// Atomic temp+rename write used by shell steps and session undo (no unsafe).
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent")
    })?;
    fs::create_dir_all(parent)?;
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
                }
                return result;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "temporary file collision limit reached",
    ))
}
