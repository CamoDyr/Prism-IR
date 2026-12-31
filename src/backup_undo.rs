//! Safe snapshot restoration for `prism undo`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::backup_undo_apply::apply_undo;
use super::backup_undo_parse::parse_meta;
use super::{no_snapshot_diag, parse_run_id, undo_diag, BACKUP_DIR};
use crate::diagnostics::Diagnostic;
use crate::fs_identity::{canonical_path, is_reparse_point};

fn latest_run(
    backup_canon: &Path,
    root_canon: &Path,
) -> Result<Option<(String, PathBuf)>, Diagnostic> {
    let mut runs: Vec<(u64, PathBuf)> = Vec::new();
    let rd = fs::read_dir(backup_canon)
        .map_err(|e| undo_diag(backup_canon, format!("Cannot list backup snapshots: {}", e)))?;
    for item in rd {
        let item =
            item.map_err(|e| undo_diag(backup_canon, format!("Cannot read backup entry: {}", e)))?;
        let name = item.file_name().to_string_lossy().into_owned();
        let Some(id) = parse_run_id(&name) else {
            continue;
        };
        let path = item.path();
        let ft = item
            .file_type()
            .map_err(|e| undo_diag(&path, format!("Cannot inspect backup entry: {}", e)))?;
        if !ft.is_dir() || ft.is_symlink() || is_reparse_point(&path) {
            return Err(undo_diag(
                &path,
                format!("Backup entry '{}' must be a real directory", name),
            ));
        }
        let canon = canonical_path(&path)
            .map_err(|e| undo_diag(&path, format!("Cannot resolve backup entry: {}", e)))?;
        if !canon.starts_with(backup_canon)
            || !canon.starts_with(root_canon)
            || canon == backup_canon
        {
            return Err(undo_diag(
                &path,
                "Backup entry escapes the project root".into(),
            ));
        }
        runs.push((id, path));
    }
    runs.sort_by_key(|(id, _)| *id);
    let Some((_, run_dir)) = runs.last().cloned() else {
        return Ok(None);
    };
    let run_name = run_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "run".to_string());
    Ok(Some((run_name, run_dir)))
}

pub(super) fn undo_last() -> Result<(String, usize, usize), Diagnostic> {
    let cwd = std::env::current_dir().map_err(|e| {
        undo_diag(
            Path::new(BACKUP_DIR),
            format!("Cannot determine current directory: {}", e),
        )
    })?;
    undo_last_in(&cwd)
}

pub(super) fn undo_last_in(root: &Path) -> Result<(String, usize, usize), Diagnostic> {
    let root_canon = canonical_path(root)
        .map_err(|e| undo_diag(root, format!("Cannot resolve project directory: {}", e)))?;
    let backup_dir = root.join(BACKUP_DIR);
    let backup_canon = match fs::symlink_metadata(&backup_dir) {
        Ok(m) => {
            if !m.is_dir() || is_reparse_point(&backup_dir) {
                return Err(undo_diag(
                    &backup_dir,
                    "Backup directory '.prism_backup' must be a real directory".into(),
                ));
            }
            let canon = canonical_path(&backup_dir).map_err(|e| {
                undo_diag(
                    &backup_dir,
                    format!("Cannot resolve backup directory: {}", e),
                )
            })?;
            if !canon.starts_with(&root_canon) || canon == root_canon {
                return Err(undo_diag(
                    &backup_dir,
                    "Backup directory escapes the project root".into(),
                ));
            }
            canon
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(no_snapshot_diag()),
        Err(e) => {
            return Err(undo_diag(
                &backup_dir,
                format!("Cannot inspect backup directory: {}", e),
            ))
        }
    };
    let Some((run_name, run_dir)) = latest_run(&backup_canon, &root_canon)? else {
        return Err(no_snapshot_diag());
    };
    let entries = parse_meta(&run_dir, &root_canon)?;
    let (restored, removed) = apply_undo(&entries, &run_dir)?;
    Ok((run_name, restored, removed))
}
