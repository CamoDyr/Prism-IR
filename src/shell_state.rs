//! Persistent session state and Poka-Yoke invariants for `prism shell`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::exec_guard::ToolConfig;
use crate::fs_identity::{self, FileId};
use crate::sandbox_guard;
use crate::shell_fs::{is_protected_path_abs, MAX_UNDO_BYTES};
use crate::v10::profile::Profile;

pub const DEFAULT_FUEL: u64 = 500_000;

#[derive(Clone, Debug)]
pub struct ShellSession {
    pub session_id: String,
    pub sandbox_root: PathBuf,
    pub sandbox_id: FileId,
    pub fuel_left: u64,
    pub total_written: u64,
    pub tainted: bool,
    pub strict_taint: bool,
    pub allow_model_reset_taint: bool,
    pub snapshots: BTreeMap<String, Option<Vec<u8>>>,
    pub snapshot_bytes: u64,
    pub default_lib: String,
    pub tools: Option<ToolConfig>,
    pub profile: Profile,
}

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

impl ShellSession {
    pub fn new(
        sandbox_root: PathBuf,
        sandbox_id: FileId,
        strict_taint: bool,
        default_lib: String,
        tools: Option<ToolConfig>,
    ) -> Self {
        ShellSession {
            session_id: "shell-1".to_string(),
            sandbox_root,
            sandbox_id,
            fuel_left: DEFAULT_FUEL,
            total_written: 0,
            tainted: false,
            strict_taint,
            allow_model_reset_taint: true,
            snapshots: BTreeMap::new(),
            snapshot_bytes: 0,
            default_lib,
            tools,
            profile: Profile::V09,
        }
    }

    /// Validate a sandbox directory and open a fresh session.
    pub fn open(
        sandbox_root: &Path,
        strict_taint: bool,
        default_lib: String,
        tools: Option<ToolConfig>,
    ) -> Result<Self, Diagnostic> {
        let root = sandbox_guard::validate_sandbox_dir(sandbox_root)?;
        let id = sandbox_guard::capture_sandbox_identity(&root)?;
        Ok(Self::new(root, id, strict_taint, default_lib, tools))
    }

    /// Re-verify the sandbox root identity before every step (junction swap guard).
    pub fn verify_sandbox(&self) -> Result<(), Diagnostic> {
        sandbox_guard::verify_sandbox_identity(&self.sandbox_root, &self.sandbox_id)
    }

    /// Resolve a shell-relative path strictly inside the verified sandbox.
    pub fn resolve_path(&self, rel: &str) -> Result<PathBuf, Diagnostic> {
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
        let root = &self.sandbox_root;
        let candidate = root.join(&clean);
        let mut probe = root.clone();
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
        if is_protected_path_abs(&real) {
            return Err(protected_diag(rel));
        }
        if fs::symlink_metadata(&candidate).is_ok() {
            let target = fs::canonicalize(&candidate)
                .map_err(|_| path_diag("cannot canonicalize target"))?;
            if !target.starts_with(root) {
                return Err(path_diag("target escapes the sandbox root"));
            }
            if is_protected_path_abs(&target) {
                return Err(protected_diag(rel));
            }
            return Ok(target);
        }
        // Rebuild the not-yet-existing target from the canonical ancestor (long-name,
        // real-case parent) so snapshot keys for aliases and 8.3 names stay identical.
        let suffix = candidate.strip_prefix(ancestor).unwrap_or(Path::new(""));
        let resolved = real.join(suffix);
        if is_protected_path_abs(&resolved) {
            return Err(protected_diag(rel));
        }
        Ok(resolved)
    }

    /// Canonical sandbox-relative key for session snapshots (case/alias normalised).
    fn snapshot_key(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.sandbox_root).unwrap_or(path);
        let mut out = String::new();
        for comp in rel.components() {
            if let Component::Normal(name) = comp {
                if !out.is_empty() {
                    out.push('/');
                }
                out.push_str(&name.to_string_lossy());
            }
        }
        out
    }

    /// Snapshot the original bytes (or absence) of a file before its first session change.
    pub fn record_original(&mut self, rel: &str, path: &Path) -> Result<(), Diagnostic> {
        let key = self.snapshot_key(path);
        if key.is_empty() {
            return Err(diag(
                "E_SANDBOX",
                rel,
                format!("Shell path '{}' rejected", rel),
                "Use sandbox-relative paths like notes/a.txt.",
            ));
        }
        if self.snapshots.contains_key(&key) {
            return Ok(());
        }
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if fs_identity::is_reparse_point(path) || !meta.is_file() {
                    return Err(diag(
                        "E_IO",
                        rel,
                        format!("Cannot snapshot '{}': not a regular file", rel),
                        "Write only regular files inside the sandbox.",
                    ));
                }
                if meta.len() > MAX_UNDO_BYTES {
                    return Err(diag(
                        "E_WRITE_QUOTA",
                        rel,
                        format!("Cannot snapshot '{}': file exceeds undo quota", rel),
                        "Session undo snapshots are capped at 5 MiB total.",
                    ));
                }
                let bytes = fs::read(path).map_err(|e| {
                    diag(
                        "E_IO",
                        rel,
                        format!("Cannot snapshot '{}': {}", rel, e),
                        "Check file permissions inside the sandbox.",
                    )
                })?;
                let new_total = self.snapshot_bytes.saturating_add(bytes.len() as u64);
                if new_total > MAX_UNDO_BYTES {
                    return Err(diag(
                        "E_WRITE_QUOTA",
                        rel,
                        "Session undo snapshot quota (5 MiB) exceeded",
                        "Use (step (undo-session)) to reset snapshots or write smaller files.",
                    ));
                }
                self.snapshot_bytes = new_total;
                self.snapshots.insert(key, Some(bytes));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.snapshots.insert(key, None);
            }
            Err(e) => {
                return Err(diag(
                    "E_IO",
                    rel,
                    format!("Cannot inspect '{}': {}", rel, e),
                    "Check sandbox permissions.",
                ))
            }
        }
        Ok(())
    }
}
