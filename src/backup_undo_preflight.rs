//! Read-only preflight checks for `prism undo`: payloads, target permissions and originals.
//!
//! Everything here runs before the first target is touched, so a rejection (`E_UNDO`) can
//! never leave a partially restored project.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;

use super::backup_undo_parse::Entry;
use super::undo_diag;
use crate::diagnostics::Diagnostic;
use crate::fs_identity::is_reparse_point;

pub(super) struct Original {
    pub(super) existed: bool,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn read_payloads(
    run_dir: &Path,
    entries: &[Entry],
) -> Result<Vec<Option<Vec<u8>>>, Diagnostic> {
    let mut payloads = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.existed {
            let backup_path = run_dir.join(&entry.backup_name);
            let bytes = fs::read(&backup_path).map_err(|e| {
                undo_diag(
                    &backup_path,
                    format!(
                        "Cannot read snapshot payload '{}': {}",
                        backup_path.display(),
                        e
                    ),
                )
            })?;
            payloads.push(Some(bytes));
        } else {
            payloads.push(None);
        }
    }
    Ok(payloads)
}

pub(super) fn inspect_target(entry: &Entry) -> Result<Original, Diagnostic> {
    let target = &entry.target;
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if !meta.is_file() || is_reparse_point(target) {
                return Err(undo_diag(
                    target,
                    format!(
                        "Snapshot target '{}' exists and is not a regular file",
                        target.display()
                    ),
                ));
            }
            if meta.permissions().readonly() {
                let verb = if entry.existed { "restore" } else { "remove" };
                return Err(undo_diag(
                    target,
                    format!(
                        "Cannot {} read-only snapshot target '{}'",
                        verb,
                        target.display()
                    ),
                ));
            }
            if entry.existed {
                OpenOptions::new().write(true).open(target).map_err(|e| {
                    undo_diag(
                        target,
                        format!("Cannot restore '{}': {}", target.display(), e),
                    )
                })?;
            }
            let bytes = fs::read(target).map_err(|e| {
                undo_diag(
                    target,
                    format!(
                        "Cannot inspect snapshot target '{}': {}",
                        target.display(),
                        e
                    ),
                )
            })?;
            Ok(Original {
                existed: true,
                bytes,
            })
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Original {
            existed: false,
            bytes: Vec::new(),
        }),
        Err(e) => Err(undo_diag(
            target,
            format!(
                "Cannot inspect snapshot target '{}': {}",
                target.display(),
                e
            ),
        )),
    }
}

pub(super) fn check_backup_cleanup(run_dir: &Path) -> Result<(), Diagnostic> {
    let rd = fs::read_dir(run_dir)
        .map_err(|e| undo_diag(run_dir, format!("Cannot list backup snapshot: {}", e)))?;
    for item in rd {
        let item =
            item.map_err(|e| undo_diag(run_dir, format!("Cannot read snapshot entry: {}", e)))?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| undo_diag(&path, format!("Cannot inspect snapshot entry: {}", e)))?;
        if meta.permissions().readonly() {
            return Err(undo_diag(
                &path,
                format!(
                    "Snapshot entry '{}' is read-only and cannot be cleaned up",
                    path.display()
                ),
            ));
        }
    }
    Ok(())
}
