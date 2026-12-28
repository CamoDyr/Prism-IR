//! Persistent session state and Poka-Yoke invariants for `prism shell`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::exec_guard::ToolConfig;
use crate::fs_identity::{self, FileId};
use crate::sandbox_guard;
use crate::shell_fs::{atomic_write, is_protected_rel, MAX_UNDO_BYTES};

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
    pub snapshots: BTreeMap<String, Option<Vec<u8>>>,
    pub snapshot_bytes: u64,
    pub default_lib: String,
    pub tools: Option<ToolConfig>,
}

fn diag(code: &str, node: &str, message: impl Into<String>, hint: &str) -> Diagnostic {
    Diagnostic::new(code, node, 1, 1, message, hint)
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
            snapshots: BTreeMap::new(),
            snapshot_bytes: 0,
            default_lib,
            tools,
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
        if is_protected_rel(rel) {
            return Err(diag(
                "E_PROTECTED_PATH",
                rel,
                format!("Refusing to access protected path '{}'", rel),
                "Cargo.toml, package.json, .env*, *.pem, .ssh, .git, prism-tools.json and internal state directories are protected.",
            ));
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
        Ok(candidate)
    }

    /// Snapshot the original bytes (or absence) of a file before its first session change.
    pub fn record_original(&mut self, rel: &str, path: &Path) -> Result<(), Diagnostic> {
        if self.snapshots.contains_key(rel) {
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
                self.snapshots.insert(rel.to_string(), Some(bytes));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.snapshots.insert(rel.to_string(), None);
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

    /// Transactionally restore every file touched by this session to its initial state.
    pub fn undo_session(&mut self) -> Result<(usize, usize), Diagnostic> {
        let entries: Vec<(String, Option<Vec<u8>>)> = self
            .snapshots
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut restored = 0usize;
        let mut removed = 0usize;
        for (rel, original) in entries {
            let path = self.resolve_path(&rel)?;
            match original {
                Some(bytes) => {
                    atomic_write(&path, &bytes).map_err(|e| {
                        diag(
                            "E_IO",
                            &rel,
                            format!("Cannot restore '{}': {}", rel, e),
                            "Check sandbox permissions and re-run (step (undo-session)).",
                        )
                    })?;
                    restored += 1;
                }
                None => {
                    if fs::symlink_metadata(&path).is_ok() {
                        fs::remove_file(&path).map_err(|e| {
                            diag(
                                "E_IO",
                                &rel,
                                format!("Cannot remove '{}' during undo: {}", rel, e),
                                "Check sandbox permissions and re-run (step (undo-session)).",
                            )
                        })?;
                        removed += 1;
                    }
                }
            }
        }
        self.snapshots.clear();
        self.snapshot_bytes = 0;
        self.total_written = 0;
        Ok((restored, removed))
    }
}
