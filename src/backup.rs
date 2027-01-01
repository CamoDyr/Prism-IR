//! Poka-Yoke output protection and lightweight `.prism_backup/` snapshots with `prism undo`.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::fs_identity::{canonical_path, file_id};

#[path = "backup_alias.rs"]
mod backup_alias;
#[path = "backup_guard.rs"]
mod backup_guard;
#[path = "backup_path.rs"]
mod backup_path;
#[path = "backup_snapshot.rs"]
mod backup_snapshot;
#[path = "backup_undo.rs"]
mod backup_undo;
#[path = "backup_undo_apply.rs"]
mod backup_undo_apply;
#[path = "backup_undo_meta.rs"]
mod backup_undo_meta;
#[path = "backup_undo_parse.rs"]
mod backup_undo_parse;
#[path = "backup_undo_preflight.rs"]
mod backup_undo_preflight;

pub(crate) const BACKUP_DIR: &str = ".prism_backup";
pub(crate) const MAX_RUNS: usize = 10;
pub(crate) const META_FILE: &str = "meta.txt";

fn protected_name(lower: &str) -> bool {
    lower == "cargo.toml"
        || lower == "cargo.lock"
        || lower == "package.json"
        || lower == "prism-tools.json"
        || lower == "build.rs"
        || lower == "rust-toolchain"
        || lower == "rust-toolchain.toml"
        || lower == ".gitmodules"
        || lower == ".gitattributes"
        || lower == "opencode.json"
        || lower == "opencode.jsonc"
        || lower == "credentials"
        || lower == "credentials.json"
        || lower == ".netrc"
        || lower == ".npmrc"
        || lower == ".pypirc"
        || matches!(
            lower,
            "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "id_ecdsa_sk" | "id_ed25519_sk"
        )
        || lower.starts_with(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
        || lower == ".ssh"
}

pub fn is_protected_path(path: &Path) -> bool {
    path.components().any(|comp| match comp {
        Component::Normal(name) => {
            let lower = name.to_string_lossy().to_ascii_lowercase();
            matches!(
                lower.as_str(),
                ".git"
                    | ".ssh"
                    | ".aws"
                    | ".azure"
                    | ".cargo"
                    | ".gnupg"
                    | ".kube"
                    | ".prism_backup"
                    | ".prism_mcp"
            ) || protected_name(&lower)
        }
        _ => false,
    })
}

/// Parse a strict snapshot directory name: `run-` followed by exactly 8 ASCII digits.
pub(crate) fn parse_run_id(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("run-")?;
    if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub(crate) fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() & 1 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let chars: Vec<char> = s.chars().collect();
    for pair in chars.chunks(2) {
        let hi = pair[0].to_digit(16)? as u8;
        let lo = pair[1].to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

pub(crate) fn protected_diag(path: &Path, msg: String) -> Diagnostic {
    Diagnostic::new(
        "E_PROTECTED_PATH",
        &path.to_string_lossy(),
        1,
        1,
        msg,
        "Choose an output path inside the project that is not protected, a link, hardlink, ADS or alias.",
    )
}

pub(crate) fn io_diag(code: &str, path: &Path, msg: String) -> Diagnostic {
    Diagnostic::new(
        code,
        &path.to_string_lossy(),
        1,
        1,
        msg,
        "Check that the destination path is writable and is not a protected project file.",
    )
}

pub(crate) fn undo_diag(path: &Path, msg: String) -> Diagnostic {
    Diagnostic::new(
        "E_UNDO",
        &path.to_string_lossy(),
        1,
        1,
        msg,
        "Inspect .prism_backup metadata; snapshot targets must stay inside the project and must not be protected.",
    )
}

pub(crate) fn no_snapshot_diag() -> Diagnostic {
    Diagnostic::new(
        "E_UNDO",
        BACKUP_DIR,
        1,
        1,
        "No .prism_backup snapshot is available to undo",
        "Run a prism output command (for example prism build) before prism undo.",
    )
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve an existing path or the nearest existing ancestor plus the missing suffix.
pub(crate) fn canonical_candidate(path: &Path) -> io::Result<PathBuf> {
    if fs::symlink_metadata(path).is_ok() {
        return canonical_path(path);
    }
    let mut prefix = path.to_path_buf();
    let mut suffix: Vec<OsString> = Vec::new();
    loop {
        match fs::symlink_metadata(&prefix) {
            Ok(_) => {
                let mut canon = canonical_path(&prefix)?;
                for part in suffix.iter().rev() {
                    canon.push(part);
                }
                return Ok(canon);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(name) = prefix.file_name().map(|n| n.to_os_string()) else {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "no existing ancestor",
                    ));
                };
                suffix.push(name);
                if !prefix.pop() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "no existing ancestor",
                    ));
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Inputs an output must never alias: the source plus every `.prism` file in `--lib-dir`.
///
/// The extension match is case-insensitive so an uppercase `.PRISM` library cannot be
/// overwritten on a case-insensitive filesystem. Directory listing errors are propagated:
/// silently treating an unreadable `--lib-dir` as empty would drop alias protection.
pub fn reserved_inputs(source: &Path, lib_dir: Option<&Path>) -> Result<Vec<PathBuf>, Diagnostic> {
    let mut out = vec![source.to_path_buf()];
    if let Some(dir) = lib_dir {
        let rd = fs::read_dir(dir).map_err(|e| {
            io_diag(
                "E_LIB_IO",
                dir,
                format!("Cannot list library directory '{}': {}", dir.display(), e),
            )
        })?;
        for entry in rd {
            let entry = entry.map_err(|e| {
                io_diag(
                    "E_LIB_IO",
                    dir,
                    format!(
                        "Cannot read library directory entry in '{}': {}",
                        dir.display(),
                        e
                    ),
                )
            })?;
            let path = entry.path();
            if path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("prism"))
            {
                out.push(path);
            }
        }
    }
    Ok(out)
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let a = a.to_string_lossy();
        let b = b.to_string_lossy();
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (file_id(a), file_id(b)) {
        (Ok(x), Ok(y)) => x.same_object(&y),
        _ => false,
    }
}

/// Snapshot the previous state of `files` and then write them, using `write_code` for write failures.
pub fn write_outputs_code(
    files: &[(&Path, &[u8])],
    force: bool,
    write_code: &str,
) -> Result<(), Diagnostic> {
    backup_guard::write_outputs_code_reserved(files, &[], force, write_code)
}

/// Like `write_outputs_code`, but also refuses outputs aliasing any reserved input.
pub fn write_outputs_code_reserved(
    files: &[(&Path, &[u8])],
    reserved: &[PathBuf],
    force: bool,
    write_code: &str,
) -> Result<(), Diagnostic> {
    backup_guard::write_outputs_code_reserved(files, reserved, force, write_code)
}

/// Restore the most recent snapshot and return `(run_name, restored_count, removed_count)`.
pub fn undo_last() -> Result<(String, usize, usize), Diagnostic> {
    backup_undo::undo_last()
}

/// Restore the most recent snapshot for an explicitly rooted project/sandbox.
pub fn undo_last_in(root: &Path) -> Result<(String, usize, usize), Diagnostic> {
    backup_undo::undo_last_in(root)
}
