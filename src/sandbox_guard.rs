//! Poka-Yoke startup guard for sandbox working directories (shared by prism and prism-mcp).

use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::fs_identity::{
    canonical_path, file_id, is_reparse_point, path_contains_reparse_point,
    raw_unc_or_device_prefix, FileId,
};

fn diag(path: &Path, reason: &str) -> Diagnostic {
    Diagnostic::new(
        "E_SANDBOX",
        &path.to_string_lossy(),
        1,
        1,
        format!("Unsafe sandbox directory '{}': {}", path.display(), reason),
        "Choose a dedicated project/work directory that is not a drive root, system folder, UNC/device path or symlink/junction and contains no .env, .ssh, or .pem entries.",
    )
}

fn norm(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('\\', "/").to_lowercase();
    let no_prefix = raw.strip_prefix("//?/").unwrap_or(&raw);
    no_prefix.trim_end_matches('/').to_string()
}

/// Reject canonical UNC/device namespace paths while allowing Windows `\\?\C:\...`.
fn is_unc_or_device_canonical(p: &Path) -> bool {
    let raw = p.to_string_lossy().replace('\\', "/").to_lowercase();
    if raw.starts_with("//?/unc/") || raw.starts_with("//./") || raw.starts_with("//?/volume{") {
        return true;
    }
    if let Some(rest) = raw.strip_prefix("//?/") {
        let bytes = rest.as_bytes();
        return !(bytes.len() >= 2 && bytes[0].is_ascii_lowercase() && bytes[1] == b':');
    }
    raw.starts_with("//")
}

fn is_root(n: &str) -> bool {
    n.is_empty() || (n.len() == 2 && n.ends_with(':'))
}

fn is_system(n: &str) -> bool {
    let fixed: [&str; 12] = [
        "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/dev", "/proc", "/sys",
        "/root", "/var",
    ];
    for dir in fixed {
        if n == dir || n.starts_with(&format!("{}/", dir)) {
            return true;
        }
    }
    if n == "/home" || n == "/opt" || n == "/run" || n == "/srv" {
        return true;
    }
    let win_fixed = [
        "c:/windows",
        "c:/program files",
        "c:/program files (x86)",
        "c:/programdata",
        "c:/$recycle.bin",
        "c:/system volume information",
    ];
    for dir in win_fixed {
        if n == dir || n.starts_with(&format!("{}/", dir)) {
            return true;
        }
    }
    if n == "c:/users" {
        return true;
    }
    for var in [
        "SystemRoot",
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "USERPROFILE",
        "HOME",
    ] {
        if let Ok(val) = std::env::var(var) {
            let en = norm(Path::new(&val));
            if !en.is_empty() {
                if var == "USERPROFILE" || var == "HOME" {
                    if n == en {
                        return true;
                    }
                } else if n == en || n.starts_with(&format!("{}/", en)) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_sensitive_entry(dir: &Path) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name == ".env" || name.starts_with(".env.") || name == ".ssh" || name.ends_with(".pem") {
            return Some(name);
        }
    }
    None
}

fn check_aux_reparse(canon: &Path, original: &Path) -> Result<(), Diagnostic> {
    for name in [".prism_backup", ".prism_mcp"] {
        if is_reparse_point(&canon.join(name)) {
            return Err(diag(
                original,
                &format!("'{}' must not be a symlink/junction reparse point", name),
            ));
        }
    }
    Ok(())
}

fn validate_canonical(canon: &Path, original: &Path) -> Result<(), Diagnostic> {
    if !canon.is_dir() {
        return Err(diag(original, "path is not a directory"));
    }
    if is_unc_or_device_canonical(canon) {
        return Err(diag(original, "UNC/device namespace path is forbidden"));
    }
    let n = norm(canon);
    if is_root(&n) {
        return Err(diag(original, "drive/root directory is forbidden"));
    }
    if is_system(&n) {
        return Err(diag(original, "system folder is forbidden"));
    }
    if let Some(bad) = has_sensitive_entry(canon) {
        return Err(diag(
            original,
            &format!("contains sensitive entry '{}'", bad),
        ));
    }
    check_aux_reparse(canon, original)
}

/// Validate an existing sandbox directory and return its canonical path.
pub fn validate_sandbox_dir(path: &Path) -> Result<PathBuf, Diagnostic> {
    if raw_unc_or_device_prefix(path) {
        return Err(diag(path, "raw UNC/device paths are forbidden"));
    }
    if is_reparse_point(path) {
        return Err(diag(path, "symlink/junction reparse point is forbidden"));
    }
    let canon = fs::canonicalize(path)
        .map_err(|_| diag(path, "directory does not exist or is not accessible"))?;
    if is_unc_or_device_canonical(&canon) {
        return Err(diag(path, "UNC/device namespace path is forbidden"));
    }
    if is_reparse_point(&canon) {
        return Err(diag(path, "symlink/junction reparse point is forbidden"));
    }
    validate_canonical(&canon, path)?;
    Ok(canon)
}

fn verify_root_state(root: &Path) -> Result<(), Diagnostic> {
    if is_unc_or_device_canonical(root) {
        return Err(diag(root, "UNC/device namespace path is forbidden"));
    }
    if is_reparse_point(root) {
        return Err(diag(root, "symlink/junction reparse point is forbidden"));
    }
    if path_contains_reparse_point(root) {
        return Err(diag(root, "path contains a symlink/junction reparse point"));
    }
    Ok(())
}

/// Capture the Windows file identity of a validated canonical sandbox root.
pub fn capture_sandbox_identity(root: &Path) -> Result<FileId, Diagnostic> {
    verify_root_state(root)?;
    let canon =
        canonical_path(root).map_err(|_| diag(root, "sandbox disappeared or is not accessible"))?;
    if is_unc_or_device_canonical(&canon) || norm(&canon) != norm(root) {
        return Err(diag(
            root,
            "sandbox path resolves elsewhere (possible symlink/junction swap)",
        ));
    }
    validate_canonical(&canon, root)?;
    file_id(root).map_err(|e| diag(root, &format!("cannot read sandbox identity: {}", e)))
}

/// Re-verify that the sandbox root still resolves to the same directory object.
pub fn verify_sandbox_identity(root: &Path, expected: &FileId) -> Result<(), Diagnostic> {
    verify_root_state(root)?;
    let canon =
        canonical_path(root).map_err(|_| diag(root, "sandbox disappeared or is not accessible"))?;
    if is_unc_or_device_canonical(&canon) || norm(&canon) != norm(root) {
        return Err(diag(
            root,
            "sandbox path resolved to a different directory (possible symlink/junction swap)",
        ));
    }
    validate_canonical(&canon, root)?;
    let id =
        file_id(root).map_err(|e| diag(root, &format!("cannot read sandbox identity: {}", e)))?;
    if !expected.same_object(&id) {
        return Err(diag(
            root,
            "sandbox directory identity changed (possible directory swap)",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prism_sbx_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_root_system_and_raw_unc_paths() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        assert_eq!(
            validate_sandbox_dir(Path::new(root)).unwrap_err().code,
            "E_SANDBOX"
        );
        if cfg!(windows) {
            assert_eq!(
                validate_sandbox_dir(Path::new("C:\\Windows"))
                    .unwrap_err()
                    .code,
                "E_SANDBOX"
            );
        }
        for bad in [
            "\\\\localhost\\C$\\Windows",
            "\\\\localhost\\C$\\",
            "\\\\.\\C:\\Windows",
            "\\\\?\\UNC\\localhost\\C$\\Windows",
            "\\\\?\\C:\\Windows",
            "//localhost/C$/Windows",
        ] {
            assert_eq!(
                validate_sandbox_dir(Path::new(bad)).unwrap_err().code,
                "E_SANDBOX",
                "{}",
                bad
            );
        }
    }

    #[test]
    fn rejects_sensitive_entries_and_accepts_safe_dir() {
        let good = temp_dir("good");
        let canon = validate_sandbox_dir(&good).unwrap();
        let id = capture_sandbox_identity(&canon).unwrap();
        assert!(verify_sandbox_identity(&canon, &id).is_ok());
        fs::write(good.join(".env"), "SECRET=1").unwrap();
        assert_eq!(validate_sandbox_dir(&good).unwrap_err().code, "E_SANDBOX");
        let _ = fs::remove_dir_all(&good);
        for (name, file) in [("bad_ssh", None), ("bad_pem", Some("key.pem"))] {
            let d = temp_dir(name);
            match file {
                Some(f) => fs::write(d.join(f), "pem").unwrap(),
                None => fs::create_dir_all(d.join(".ssh")).unwrap(),
            }
            assert_eq!(validate_sandbox_dir(&d).unwrap_err().code, "E_SANDBOX");
            let _ = fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn identity_detects_directory_replacement() {
        let dir = temp_dir("swap");
        let canon = validate_sandbox_dir(&dir).unwrap();
        let id = capture_sandbox_identity(&canon).unwrap();
        assert!(verify_sandbox_identity(&canon, &id).is_ok());
        let old = dir.with_file_name(format!("prism_sbx_swap_old_{}", std::process::id()));
        let _ = fs::remove_dir_all(&old);
        fs::rename(&dir, &old).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let canon2 = validate_sandbox_dir(&dir).unwrap();
        assert_eq!(
            verify_sandbox_identity(&canon2, &id).unwrap_err().code,
            "E_SANDBOX"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&old);
    }
}
