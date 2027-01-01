//! Snapshot creation, run naming and pruning for `.prism_backup/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::backup_path::SafeTarget;
use super::{hex_encode, io_diag, parse_run_id, BACKUP_DIR, MAX_RUNS, META_FILE};
use crate::diagnostics::Diagnostic;
use crate::fs_identity::{canonical_path, is_reparse_point};

pub(super) fn list_valid_runs(root: &Path) -> Vec<(u64, PathBuf)> {
    let mut runs: Vec<(u64, PathBuf)> = fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let id = parse_run_id(&name)?;
                    let path = e.path();
                    let ft = e.file_type().ok()?;
                    if !ft.is_dir() || ft.is_symlink() || is_reparse_point(&path) {
                        return None;
                    }
                    Some((id, path))
                })
                .collect()
        })
        .unwrap_or_default();
    runs.sort_by_key(|(id, _)| *id);
    runs
}

/// Registry binding snapshot metadata to state outside the run directory.
///
/// `prism undo` only restores a run whose name and SHA-256 digest over
/// `meta.txt` plus every payload appear in `.prism_backup/registry.txt`.
/// A well-formed but unregistered (forged or legacy) run directory is
/// rejected fail-closed. The registry is append-only, so run ids are
/// never reused after undo/prune and the last entry for a run wins.
pub(super) const REGISTRY_FILE: &str = "registry.txt";

pub(super) fn snapshot_digest(
    run_dir: &Path,
    meta: &[u8],
    payloads: &[String],
) -> io::Result<String> {
    let mut data = Vec::new();
    data.extend_from_slice(meta);
    for name in payloads {
        data.push(0);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        data.extend_from_slice(&fs::read(run_dir.join(name))?);
    }
    Ok(crate::sha256::sha256_hex(&data))
}

fn registry_max_id(backup_dir: &Path) -> u64 {
    fs::read_to_string(backup_dir.join(REGISTRY_FILE))
        .map(|text| {
            text.lines()
                .filter_map(|line| line.split('\t').next())
                .filter_map(parse_run_id)
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn append_registry(backup_dir: &Path, run_name: &str, digest: &str) -> io::Result<()> {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(backup_dir.join(REGISTRY_FILE))?;
    file.write_all(format!("{}\t{}\n", run_name, digest).as_bytes())?;
    file.sync_all()
}

fn remove_dir_all_retry(path: &Path) -> io::Result<()> {
    // Concurrent builds sharing a project root can prune the same old run;
    // on Windows that surfaces as a transient sharing/permission error while
    // the other process deletes it. Retry briefly, then surface the failure
    // (and the retained snapshot) instead of silently ignoring it.
    let mut attempt = 0;
    loop {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && attempt < 50 => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(e),
        }
    }
}

pub(super) fn prune_runs(backup_dir: &Path, root_canon: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let runs = list_valid_runs(backup_dir);
    if runs.len() > MAX_RUNS {
        for (_, old) in &runs[..runs.len() - MAX_RUNS] {
            match canonical_path(old) {
                Ok(canon) if canon.starts_with(root_canon) && !is_reparse_point(old) => {
                    match remove_dir_all_retry(old) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => errors.push(format!(
                            "cannot prune retained snapshot '{}': {}",
                            old.display(),
                            e
                        )),
                    }
                }
                Ok(_) => errors.push(format!(
                    "refusing to prune snapshot '{}' outside the project root",
                    old.display()
                )),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => errors.push(format!(
                    "cannot resolve retained snapshot '{}': {}",
                    old.display(),
                    e
                )),
            }
        }
    }
    errors
}

pub(super) fn remove_snapshot(run_dir: &Path) -> io::Result<()> {
    remove_dir_all_retry(run_dir)
}

pub(super) fn create_snapshot(
    cwd: &Path,
    root_canon: &Path,
    targets: &[SafeTarget],
) -> Result<(PathBuf, PathBuf), Diagnostic> {
    let backup_dir = cwd.join(BACKUP_DIR);
    match fs::symlink_metadata(&backup_dir) {
        Ok(m) => {
            if !m.is_dir() || is_reparse_point(&backup_dir) {
                return Err(io_diag(
                    "E_BACKUP",
                    &backup_dir,
                    "'.prism_backup' must be a real directory inside the project".into(),
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&backup_dir).map_err(|e| {
                io_diag(
                    "E_BACKUP",
                    &backup_dir,
                    format!("Cannot create .prism_backup: {}", e),
                )
            })?;
        }
        Err(e) => {
            return Err(io_diag(
                "E_BACKUP",
                &backup_dir,
                format!("Cannot inspect .prism_backup: {}", e),
            ))
        }
    }
    let backup_canon = canonical_path(&backup_dir).map_err(|e| {
        io_diag(
            "E_BACKUP",
            &backup_dir,
            format!("Cannot resolve .prism_backup: {}", e),
        )
    })?;
    if !backup_canon.starts_with(root_canon) || backup_canon == root_canon {
        return Err(io_diag(
            "E_BACKUP",
            &backup_dir,
            "'.prism_backup' escapes the project directory".into(),
        ));
    }
    let runs = list_valid_runs(&backup_dir);
    let max = runs
        .iter()
        .map(|(id, _)| *id)
        .max()
        .unwrap_or(0)
        .max(registry_max_id(&backup_dir));
    let mut next_id = max
        .checked_add(1)
        .filter(|v| *v <= 99_999_999)
        .ok_or_else(|| {
            io_diag(
                "E_BACKUP",
                &backup_dir,
                "Backup run id space is exhausted".into(),
            )
        })?;
    let mut attempts = 0usize;
    let run_dir = loop {
        let run_name = format!("run-{:08}", next_id);
        let run_dir = backup_dir.join(&run_name);
        match fs::create_dir(&run_dir) {
            Ok(()) => break run_dir,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                attempts += 1;
                if attempts > 1024 {
                    return Err(io_diag(
                        "E_BACKUP",
                        &run_dir,
                        format!("Backup run directory '{}' cannot be allocated", run_name),
                    ));
                }
                next_id = next_id
                    .checked_add(1)
                    .filter(|v| *v <= 99_999_999)
                    .ok_or_else(|| {
                        io_diag(
                            "E_BACKUP",
                            &backup_dir,
                            "Backup run id space is exhausted".into(),
                        )
                    })?;
            }
            Err(e) => {
                return Err(io_diag(
                    "E_BACKUP",
                    &run_dir,
                    format!("Cannot create backup snapshot: {}", e),
                ))
            }
        }
    };
    let mut meta = String::new();
    for (idx, target) in targets.iter().enumerate() {
        if target.existing {
            if let Err(e) = fs::copy(&target.lexical, run_dir.join(format!("file-{}", idx))) {
                let retained = match remove_dir_all_retry(&run_dir) {
                    Ok(()) => String::new(),
                    Err(c) => format!(
                        "; snapshot cleanup failed ({}); snapshot retained at '{}'",
                        c,
                        run_dir.display()
                    ),
                };
                return Err(io_diag(
                    "E_BACKUP",
                    &target.lexical,
                    format!(
                        "Cannot snapshot '{}': {}{}",
                        target.lexical.display(),
                        e,
                        retained
                    ),
                ));
            }
        }
        meta.push_str(&format!(
            "{}\t{}\t{}\n",
            if target.existing { "1" } else { "0" },
            idx,
            hex_encode(target.relative.to_string_lossy().as_bytes())
        ));
    }
    let payloads: Vec<String> = targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.existing)
        .map(|(idx, _)| format!("file-{}", idx))
        .collect();
    let registered = fs::write(run_dir.join(META_FILE), meta.as_bytes())
        .and_then(|()| snapshot_digest(&run_dir, meta.as_bytes(), &payloads))
        .and_then(|digest| {
            let run_name = run_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            append_registry(&backup_dir, &run_name, &digest)
        });
    if let Err(e) = registered {
        let retained = match remove_dir_all_retry(&run_dir) {
            Ok(()) => String::new(),
            Err(c) => format!(
                "; snapshot cleanup failed ({}); snapshot retained at '{}'",
                c,
                run_dir.display()
            ),
        };
        return Err(io_diag(
            "E_BACKUP",
            &run_dir,
            format!("Cannot register snapshot metadata: {}{}", e, retained),
        ));
    }
    Ok((backup_dir, run_dir))
}
