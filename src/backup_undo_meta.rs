//! Validation of snapshot metadata target paths for `prism undo`.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::{canonical_candidate, is_protected_path, undo_diag, BACKUP_DIR};
use crate::diagnostics::Diagnostic;
use crate::fs_identity::{
    file_id, lexical_path_hazard, path_contains_reparse_point, raw_unc_or_device_prefix,
};

pub(super) fn validate_meta_target(text: &str, root_canon: &Path) -> Result<PathBuf, Diagnostic> {
    let raw = Path::new(text);
    if text.is_empty() {
        return Err(undo_diag(
            raw,
            "Snapshot metadata contains an empty path".into(),
        ));
    }
    if raw_unc_or_device_prefix(raw) || raw.is_absolute() {
        return Err(undo_diag(
            raw,
            format!("Snapshot metadata path '{}' must be relative", text),
        ));
    }
    if let Some(hazard) = lexical_path_hazard(raw) {
        return Err(undo_diag(
            raw,
            format!("Snapshot metadata path '{}' is unsafe: {}", text, hazard),
        ));
    }
    let mut rel = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(name) => {
                let s = name.to_string_lossy();
                if s.contains('\0') {
                    return Err(undo_diag(raw, "Snapshot metadata path contains NUL".into()));
                }
                if s.eq_ignore_ascii_case(BACKUP_DIR) {
                    return Err(undo_diag(
                        raw,
                        format!(
                            "Snapshot metadata path '{}' targets the backup directory",
                            text
                        ),
                    ));
                }
                rel.push(name);
            }
            _ => {
                return Err(undo_diag(
                    raw,
                    format!(
                        "Snapshot metadata path '{}' is not a clean relative path",
                        text
                    ),
                ))
            }
        }
    }
    if rel.as_os_str().is_empty() {
        return Err(undo_diag(raw, "Snapshot metadata path is empty".into()));
    }
    if is_protected_path(&rel) {
        return Err(undo_diag(
            raw,
            format!("Snapshot metadata path '{}' is protected", text),
        ));
    }
    let lexical = root_canon.join(&rel);
    if path_contains_reparse_point(&lexical) {
        return Err(undo_diag(
            &lexical,
            format!(
                "Snapshot target '{}' contains a symlink/junction/reparse point",
                lexical.display()
            ),
        ));
    }
    match fs::symlink_metadata(&lexical) {
        Ok(m) => {
            if !m.is_file() {
                return Err(undo_diag(
                    &lexical,
                    format!(
                        "Snapshot target '{}' exists and is not a regular file",
                        lexical.display()
                    ),
                ));
            }
            let id = file_id(&lexical).map_err(|e| {
                undo_diag(
                    &lexical,
                    format!(
                        "Cannot inspect snapshot target identity '{}': {}",
                        lexical.display(),
                        e
                    ),
                )
            })?;
            if id.links > 1 {
                return Err(undo_diag(
                    &lexical,
                    format!("Snapshot target '{}' is a hardlink", lexical.display()),
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(undo_diag(
                &lexical,
                format!(
                    "Cannot inspect snapshot target '{}': {}",
                    lexical.display(),
                    e
                ),
            ))
        }
    }
    let canonical = canonical_candidate(&lexical).map_err(|e| {
        undo_diag(
            &lexical,
            format!(
                "Cannot resolve snapshot target '{}': {}",
                lexical.display(),
                e
            ),
        )
    })?;
    if !canonical.starts_with(root_canon) || canonical == root_canon {
        return Err(undo_diag(
            &lexical,
            format!(
                "Snapshot target '{}' escapes the project root",
                lexical.display()
            ),
        ));
    }
    let rel_canon = canonical.strip_prefix(root_canon).unwrap_or(Path::new(""));
    let in_backup = rel_canon.components().any(|c| {
        matches!(c, Component::Normal(n) if n.to_string_lossy().eq_ignore_ascii_case(BACKUP_DIR))
    });
    if in_backup || is_protected_path(&canonical) {
        return Err(undo_diag(
            &lexical,
            format!("Snapshot target '{}' is protected", lexical.display()),
        ));
    }
    Ok(lexical)
}
