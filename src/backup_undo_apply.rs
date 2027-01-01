//! Transactional apply/rollback for `prism undo`.
//!
//! Targets are staged into temporary files only after all payloads and permissions passed
//! preflight. If staging, a rename/remove, or snapshot cleanup fails, every already-applied
//! action is rolled back from the captured original bytes so `E_UNDO` leaves no partial state.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::backup_undo_parse::Entry;
use super::backup_undo_preflight::{check_backup_cleanup, inspect_target, read_payloads, Original};
use super::undo_diag;
use crate::diagnostics::Diagnostic;

fn write_restore_temp(target: &Path, bytes: &[u8], seq: usize) -> Result<PathBuf, Diagnostic> {
    let parent = target.parent().ok_or_else(|| {
        undo_diag(
            target,
            format!("Target '{}' has no parent", target.display()),
        )
    })?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let pid = std::process::id();
    let mut counter = 0u32;
    loop {
        let tmp = parent.join(format!(
            ".{}.prism_undo_tmp_{}_{}_{}",
            name, pid, seq, counter
        ));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(mut file) => {
                let result = file.write_all(bytes).and_then(|_| file.sync_all());
                drop(file);
                if let Err(e) = result {
                    let _ = fs::remove_file(&tmp);
                    return Err(undo_diag(
                        target,
                        format!(
                            "Cannot write restore temp for '{}': {}",
                            target.display(),
                            e
                        ),
                    ));
                }
                return Ok(tmp);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                counter += 1;
                if counter > 10_000 {
                    return Err(undo_diag(
                        target,
                        format!(
                            "Cannot create restore temp for '{}': collisions",
                            target.display()
                        ),
                    ));
                }
            }
            Err(e) => {
                return Err(undo_diag(
                    target,
                    format!(
                        "Cannot create restore temp for '{}': {}",
                        target.display(),
                        e
                    ),
                ))
            }
        }
    }
}

fn ensure_parent(target: &Path, created: &mut Vec<PathBuf>) -> Result<(), Diagnostic> {
    let parent = target.parent().ok_or_else(|| {
        undo_diag(
            target,
            format!("Target '{}' has no parent", target.display()),
        )
    })?;
    if parent.is_dir() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = parent.to_path_buf();
    while !cur.exists() {
        let Some(parent_of_cur) = cur.parent().map(Path::to_path_buf) else {
            break;
        };
        missing.push(cur.clone());
        if parent_of_cur == cur {
            break;
        }
        cur = parent_of_cur;
    }
    if !cur.is_dir() {
        return Err(undo_diag(
            target,
            format!("Cannot create parent directory for '{}'", target.display()),
        ));
    }
    for dir in missing.into_iter().rev() {
        match fs::create_dir(&dir) {
            Ok(()) => created.push(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(undo_diag(
                    target,
                    format!(
                        "Cannot create parent directory for '{}': {}",
                        target.display(),
                        e
                    ),
                ))
            }
        }
    }
    Ok(())
}

fn rollback(entries: &[Entry], originals: &[Original], applied: &[usize]) -> Vec<String> {
    let mut errors = Vec::new();
    for &i in applied.iter().rev() {
        let target = &entries[i].target;
        let original = &originals[i];
        if original.existed {
            match write_restore_temp(target, &original.bytes, 900_000 + i) {
                Ok(tmp) => {
                    if let Err(e) = fs::rename(&tmp, target) {
                        let _ = fs::remove_file(&tmp);
                        errors.push(format!("cannot roll back '{}': {}", target.display(), e));
                    }
                }
                Err(d) => errors.push(d.message),
            }
        } else if let Err(e) = fs::remove_file(target) {
            if e.kind() != io::ErrorKind::NotFound {
                errors.push(format!("cannot roll back '{}': {}", target.display(), e));
            }
        }
    }
    errors
}

fn cleanup_created_dirs(created: &[PathBuf]) -> Vec<String> {
    let mut errors = Vec::new();
    for dir in created.iter().rev() {
        if let Err(e) = fs::remove_dir(dir) {
            errors.push(format!(
                "cannot remove created directory '{}': {}",
                dir.display(),
                e
            ));
        }
    }
    errors
}

fn with_cleanup(diag: Diagnostic, errors: Vec<String>) -> Diagnostic {
    if errors.is_empty() {
        diag
    } else {
        undo_diag(
            Path::new(&diag.node),
            format!("{}; cleanup failed ({})", diag.message, errors.join("; ")),
        )
    }
}

pub(super) fn apply_undo(entries: &[Entry], run_dir: &Path) -> Result<(usize, usize), Diagnostic> {
    let payloads = read_payloads(run_dir, entries)?;
    let mut originals = Vec::with_capacity(entries.len());
    for entry in entries {
        originals.push(inspect_target(entry)?);
    }
    check_backup_cleanup(run_dir)?;
    let mut staged: Vec<Option<PathBuf>> = (0..entries.len()).map(|_| None).collect();
    let mut created: Vec<PathBuf> = Vec::new();
    for (seq, (entry, payload)) in entries.iter().zip(payloads.iter()).enumerate() {
        if let Some(bytes) = payload {
            let staged_result = ensure_parent(&entry.target, &mut created)
                .and_then(|_| write_restore_temp(&entry.target, bytes, seq));
            match staged_result {
                Ok(tmp) => staged[seq] = Some(tmp),
                Err(diag) => {
                    for tmp in staged.iter().flatten() {
                        let _ = fs::remove_file(tmp);
                    }
                    return Err(with_cleanup(diag, cleanup_created_dirs(&created)));
                }
            }
        }
    }
    let mut restored = 0usize;
    let mut removed = 0usize;
    let mut applied: Vec<usize> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let outcome: Result<bool, String> = if entry.existed {
            match staged[i].as_deref() {
                Some(tmp) => fs::rename(tmp, &entry.target)
                    .map(|_| true)
                    .map_err(|e| format!("Cannot restore '{}': {}", entry.target.display(), e)),
                None => Err(format!(
                    "Missing staged restore for '{}'",
                    entry.target.display()
                )),
            }
        } else if originals[i].existed {
            fs::remove_file(&entry.target)
                .map(|_| false)
                .map_err(|e| format!("Cannot remove '{}': {}", entry.target.display(), e))
        } else {
            Ok(false)
        };
        match outcome {
            Ok(was_restore) => {
                if entry.existed || originals[i].existed {
                    applied.push(i);
                }
                if was_restore {
                    restored += 1;
                } else if originals[i].existed {
                    removed += 1;
                }
            }
            Err(mut message) => {
                for tmp in staged.iter().flatten() {
                    let _ = fs::remove_file(tmp);
                }
                let mut errors = rollback(entries, &originals, &applied);
                errors.extend(cleanup_created_dirs(&created));
                if !errors.is_empty() {
                    message.push_str(&format!(
                        "; rollback/cleanup incomplete ({})",
                        errors.join("; ")
                    ));
                }
                return Err(undo_diag(&entry.target, message));
            }
        }
    }
    if let Err(e) = fs::remove_dir_all(run_dir) {
        let mut errors = rollback(entries, &originals, &applied);
        errors.extend(cleanup_created_dirs(&created));
        let extra = if errors.is_empty() {
            String::new()
        } else {
            format!("; rollback/cleanup incomplete ({})", errors.join("; "))
        };
        return Err(undo_diag(
            run_dir,
            format!(
                "Cannot clean up snapshot directory '{}'; snapshot retained and restoration rolled back: {}{}",
                run_dir.display(),
                e,
                extra
            ),
        ));
    }
    Ok((restored, removed))
}
