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

pub(super) fn prune_runs(backup_dir: &Path, root_canon: &Path) {
    let runs = list_valid_runs(backup_dir);
    if runs.len() > MAX_RUNS {
        for (_, old) in &runs[..runs.len() - MAX_RUNS] {
            if let Ok(canon) = canonical_path(old) {
                if canon.starts_with(root_canon) && !is_reparse_point(old) {
                    let _ = fs::remove_dir_all(old);
                }
            }
        }
    }
}

pub(super) fn create_snapshot(
    cwd: &Path,
    root_canon: &Path,
    targets: &[SafeTarget],
) -> Result<PathBuf, Diagnostic> {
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
    let max = runs.iter().map(|(id, _)| *id).max().unwrap_or(0);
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
                let _ = fs::remove_dir_all(&run_dir);
                return Err(io_diag(
                    "E_BACKUP",
                    &target.lexical,
                    format!("Cannot snapshot '{}': {}", target.lexical.display(), e),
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
    if let Err(e) = fs::write(run_dir.join(META_FILE), meta.as_bytes()) {
        let _ = fs::remove_dir_all(&run_dir);
        return Err(io_diag(
            "E_BACKUP",
            &run_dir,
            format!("Cannot write snapshot metadata: {}", e),
        ));
    }
    Ok(backup_dir)
}
