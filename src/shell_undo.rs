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

/// Undo the already-applied entries, collecting failures instead of discarding them.
/// A failure here means the rollback left partial state, so the caller must report it.
fn rollback_applied(applied: &[(String, PathBuf, Option<Vec<u8>>)]) -> Vec<String> {
    let mut errors = Vec::new();
    for (rel, path, prior_bytes) in applied.iter().rev() {
        match prior_bytes {
            Some(bytes) => {
                if let Err(e) = atomic_write(path, bytes) {
                    errors.push(format!("cannot roll back '{}': {}", rel, e));
                }
            }
            None => {
                if let Err(e) = fs::remove_file(path) {
                    if e.kind() != io::ErrorKind::NotFound {
                        errors.push(format!("cannot roll back '{}': {}", rel, e));
                    }
                }
            }
        }
    }
    errors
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
        type Prepared = (String, PathBuf, Option<Vec<u8>>, Option<Vec<u8>>);
        let mut prepared: Vec<Prepared> = Vec::with_capacity(entries.len());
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
            prepared.push((rel, path, original, prior));
        }
        let mut applied: Vec<(String, PathBuf, Option<Vec<u8>>)> = Vec::new();
        let mut restored = 0usize;
        let mut removed = 0usize;
        for (rel, path, original, prior) in prepared {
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
                let mut message = format!("Cannot restore '{}': {}", rel, e);
                let errors = rollback_applied(&applied);
                if !errors.is_empty() {
                    message.push_str(&format!("; rollback incomplete ({})", errors.join("; ")));
                }
                return Err(undo_diag(&rel, message));
            }
            applied.push((rel, path, prior));
        }
        self.snapshots.clear();
        self.clear_authored_files();
        self.snapshot_bytes = 0;
        self.total_written = 0;
        Ok((restored, removed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prism_undo_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rollback_success_restores_prior_bytes_and_reports_no_errors() {
        let dir = temp_dir("ok");
        let file = dir.join("a.txt");
        fs::write(&file, "partial").unwrap();
        let applied = vec![("a.txt".to_string(), file.clone(), Some(b"orig".to_vec()))];
        assert!(rollback_applied(&applied).is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "orig");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rollback_failure_is_reported_instead_of_silently_dropped() {
        let dir = temp_dir("fail");
        // A directory cannot be removed with `remove_file`, so the rollback of a
        // "file created by this session" fails and must surface as an error.
        let blocked = dir.join("blocked");
        fs::create_dir_all(&blocked).unwrap();
        let applied = vec![("blocked".to_string(), blocked.clone(), None)];
        let errors = rollback_applied(&applied);
        assert_eq!(errors.len(), 1, "{:?}", errors);
        assert!(
            errors[0].contains("cannot roll back 'blocked'"),
            "{:?}",
            errors
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
