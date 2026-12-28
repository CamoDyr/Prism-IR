//! Strict parser/validator for snapshot `meta.txt` files.

use std::fs;
use std::path::{Path, PathBuf};

use super::backup_undo_meta::validate_meta_target;
use super::{hex_decode, undo_diag, META_FILE};
use crate::diagnostics::Diagnostic;
use crate::fs_identity::is_reparse_point;

pub(super) const MAX_SNAPSHOT_ENTRIES: usize = 64;
pub(super) const MAX_PAYLOAD_BYTES: u64 = 16 * 1024 * 1024;
pub(super) const MAX_TOTAL_PAYLOAD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_META_BYTES: u64 = 1024 * 1024;

pub(super) struct Entry {
    pub(super) existed: bool,
    pub(super) backup_name: String,
    pub(super) target: PathBuf,
}

fn check_payload(run_dir: &Path, backup_name: &str, total: &mut u64) -> Result<(), String> {
    let bp = run_dir.join(backup_name);
    match fs::symlink_metadata(&bp) {
        Ok(m) if m.is_file() && !is_reparse_point(&bp) => {
            if m.len() > MAX_PAYLOAD_BYTES {
                return Err(format!(
                    "backup payload exceeds {} byte limit",
                    MAX_PAYLOAD_BYTES
                ));
            }
            *total = total
                .checked_add(m.len())
                .ok_or_else(|| "snapshot payload total size overflow".to_string())?;
            if *total > MAX_TOTAL_PAYLOAD_BYTES {
                return Err(format!(
                    "backup payloads exceed {} byte total limit",
                    MAX_TOTAL_PAYLOAD_BYTES
                ));
            }
            Ok(())
        }
        Ok(_) => Err("backup payload is not a regular file".into()),
        Err(e) => Err(format!("missing backup payload: {}", e)),
    }
}

fn check_run_dir_entries(run_dir: &Path, entries: &[Entry]) -> Result<(), Diagnostic> {
    let mut allowed: Vec<String> = vec![META_FILE.to_string()];
    for e in entries {
        if e.existed {
            allowed.push(e.backup_name.clone());
        }
    }
    let rd = fs::read_dir(run_dir)
        .map_err(|e| undo_diag(run_dir, format!("Cannot list backup snapshot: {}", e)))?;
    for item in rd {
        let item =
            item.map_err(|e| undo_diag(run_dir, format!("Cannot read snapshot entry: {}", e)))?;
        let name = item.file_name().to_string_lossy().into_owned();
        if !allowed.iter().any(|a| a == &name) {
            return Err(undo_diag(
                run_dir,
                format!("Unexpected entry '{}' in backup snapshot", name),
            ));
        }
        let p = item.path();
        let ft = item
            .file_type()
            .map_err(|e| undo_diag(&p, format!("Cannot inspect snapshot entry: {}", e)))?;
        if !ft.is_file() || is_reparse_point(&p) {
            return Err(undo_diag(
                &p,
                "Snapshot entry must be a regular file".into(),
            ));
        }
    }
    Ok(())
}

pub(super) fn parse_meta(run_dir: &Path, root_canon: &Path) -> Result<Vec<Entry>, Diagnostic> {
    let meta_path = run_dir.join(META_FILE);
    match fs::symlink_metadata(&meta_path) {
        Ok(m) if m.is_file() && !is_reparse_point(&meta_path) => {
            if m.len() > MAX_META_BYTES {
                return Err(undo_diag(
                    &meta_path,
                    format!("Snapshot metadata exceeds {} byte limit", MAX_META_BYTES),
                ));
            }
        }
        Ok(_) => {
            return Err(undo_diag(
                &meta_path,
                "Snapshot metadata is not a regular file".into(),
            ))
        }
        Err(e) => {
            return Err(undo_diag(
                &meta_path,
                format!("Cannot inspect snapshot metadata: {}", e),
            ))
        }
    }
    let text = fs::read_to_string(&meta_path)
        .map_err(|e| undo_diag(&meta_path, format!("Cannot read snapshot metadata: {}", e)))?;
    if text.is_empty() {
        return Err(undo_diag(&meta_path, "Snapshot metadata is empty".into()));
    }
    let mut entries = Vec::new();
    let mut total_payload: u64 = 0;
    for (line_no, line) in text.lines().enumerate() {
        let bad = |msg: &str| {
            undo_diag(
                &meta_path,
                format!("Invalid snapshot metadata line {}: {}", line_no + 1, msg),
            )
        };
        if entries.len() >= MAX_SNAPSHOT_ENTRIES {
            return Err(bad(&format!(
                "snapshot has more than {} entries",
                MAX_SNAPSHOT_ENTRIES
            )));
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 3 {
            return Err(bad("expected existed<TAB>index<TAB>hex-path"));
        }
        let existed = match parts[0] {
            "0" => false,
            "1" => true,
            _ => return Err(bad("existed flag must be 0 or 1")),
        };
        if parts[1].is_empty() || !parts[1].bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad("index must be decimal digits"));
        }
        let idx: u64 = parts[1].parse().map_err(|_| bad("index is out of range"))?;
        if idx.to_string() != parts[1] || idx != entries.len() as u64 {
            return Err(bad("index must be canonical, contiguous and unique"));
        }
        let Some(raw) = hex_decode(parts[2]) else {
            return Err(bad("path hex is invalid"));
        };
        let text_path = String::from_utf8(raw).map_err(|_| bad("path is not UTF-8"))?;
        let target = validate_meta_target(&text_path, root_canon)?;
        let backup_name = format!("file-{}", idx);
        if existed {
            check_payload(run_dir, &backup_name, &mut total_payload).map_err(|m| bad(&m))?;
        }
        entries.push(Entry {
            existed,
            backup_name,
            target,
        });
    }
    check_run_dir_entries(run_dir, &entries)?;
    Ok(entries)
}
