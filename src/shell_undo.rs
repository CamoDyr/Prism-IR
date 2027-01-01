//! Transactional `(step (undo-session))` with preflight and rollback.

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::diagnostics::Diagnostic;
use crate::fs_identity;
use crate::shell_fs::atomic_write;
use crate::shell_state::ShellSession;

fn undo_diag(rel: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(
        "E_UNDO",
        rel,
        1,
        1,
        message,
        "Clear read-only permissions on session files, keep files regular and inside the sandbox, then retry (step (undo-session)).",
    )
}

impl ShellSession {
    /// Transactionally restore every file touched by this session to its initial state.
    /// Preflights all targets first; on mid-apply failure rolls back already-applied entries.
    pub fn undo_session(&mut self) -> Result<(usize, usize), Diagnostic> {
        if self.strict_taint && self.tainted {
            return Err(Diagnostic::new(
                "E_SESSION_TAINT",
                "undo-session",
                1,
                1,
                "Session is tainted; call (step (reset-taint)) before undo-session",
                "Reset session taint from the host before mutating files with undo.",
            ));
        }
        let entries: Vec<(String, Option<Vec<u8>>)> = self
            .snapshots
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut prepared: Vec<(String, PathBuf, Option<Vec<u8>>)> =
            Vec::with_capacity(entries.len());
        for (rel, original) in entries {
            let path = self.resolve_path(&rel)?;
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    if !meta.is_file() || fs_identity::is_reparse_point(&path) {
                        return Err(undo_diag(
                            &rel,
                            format!("Undo target '{}' is not a regular file", rel),
                        ));
                    }
                    if meta.permissions().readonly() {
                        let verb = if original.is_some() {
                            "restore"
                        } else {
                            "remove"
                        };
                        return Err(undo_diag(
                            &rel,
                            format!("Cannot {} read-only target '{}'", verb, rel),
                        ));
                    }
                    if original.is_some() {
                        fs::OpenOptions::new()
                            .write(true)
                            .open(&path)
                            .map_err(|e| {
                                undo_diag(&rel, format!("Cannot restore '{}': {}", rel, e))
                            })?;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(undo_diag(&rel, format!("Cannot inspect '{}': {}", rel, e))),
            }
            prepared.push((rel, path, original));
        }
        let mut applied: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
        let mut restored = 0usize;
        let mut removed = 0usize;
        for (rel, path, original) in prepared {
            let prior = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => {
                    return Err(undo_diag(
                        &rel,
                        format!("Cannot inspect '{}' before undo: {}", rel, e),
                    ))
                }
            };
            let result: io::Result<()> = match &original {
                Some(bytes) => match atomic_write(&path, bytes) {
                    Ok(()) => {
                        restored += 1;
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                None => {
                    if prior.is_some() {
                        match fs::remove_file(&path) {
                            Ok(()) => {
                                removed += 1;
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(e) = result {
                for (prior_path, prior_bytes) in applied.iter().rev() {
                    match prior_bytes {
                        Some(bytes) => {
                            let _ = atomic_write(prior_path, bytes);
                        }
                        None => {
                            let _ = fs::remove_file(prior_path);
                        }
                    }
                }
                return Err(undo_diag(&rel, format!("Cannot restore '{}': {}", rel, e)));
            }
            applied.push((path, prior));
        }
        self.snapshots.clear();
        self.clear_authored_files();
        self.snapshot_bytes = 0;
        self.total_written = 0;
        Ok((restored, removed))
    }
}
