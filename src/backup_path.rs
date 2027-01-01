//! Target validation for protected outputs: hazards, reparse points and identity.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::{
    canonical_candidate, io_diag, is_protected_path, normalize_lexical, protected_diag, BACKUP_DIR,
};
use crate::diagnostics::Diagnostic;
use crate::fs_identity::{
    canonical_path, file_id, lexical_path_hazard, path_contains_reparse_point,
    raw_unc_or_device_prefix,
};

pub(super) struct SafeTarget {
    pub(super) lexical: PathBuf,
    pub(super) canonical: PathBuf,
    pub(super) existing: bool,
    pub(super) relative: PathBuf,
}

pub(super) fn validate_target(
    path: &Path,
    _force: bool,
    root_canon: &Path,
    write_code: &str,
    cwd: &Path,
) -> Result<SafeTarget, Diagnostic> {
    if raw_unc_or_device_prefix(path) {
        return Err(protected_diag(
            path,
            format!("Refusing UNC or device output path '{}'", path.display()),
        ));
    }
    if let Some(hazard) = lexical_path_hazard(path) {
        return Err(protected_diag(
            path,
            format!("Refusing output path '{}': {}", path.display(), hazard),
        ));
    }
    let has_prefix_or_root = path
        .components()
        .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir));
    if has_prefix_or_root && !path.is_absolute() {
        return Err(protected_diag(
            path,
            format!(
                "Refusing drive-relative or root-relative output path '{}'",
                path.display()
            ),
        ));
    }
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let abs = normalize_lexical(&joined);
    if let Some(hazard) = lexical_path_hazard(&abs) {
        return Err(protected_diag(
            path,
            format!("Refusing output path '{}': {}", abs.display(), hazard),
        ));
    }
    if path_contains_reparse_point(&abs) {
        return Err(protected_diag(
            path,
            format!(
                "Refusing output path '{}': path contains a symlink/junction/reparse point",
                path.display()
            ),
        ));
    }
    if is_protected_path(path) || is_protected_path(&abs) {
        return Err(protected_diag(
            path,
            format!(
                "Refusing to overwrite protected project file '{}'",
                path.display()
            ),
        ));
    }
    let meta = match fs::symlink_metadata(&abs) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(io_diag(
                write_code,
                path,
                format!("Cannot inspect '{}': {}", path.display(), e),
            ))
        }
    };
    let (canonical, existing) = if let Some(m) = meta {
        if !m.is_file() {
            return Err(io_diag(
                write_code,
                path,
                format!(
                    "Output path '{}' exists and is not a regular file",
                    path.display()
                ),
            ));
        }
        let canon = canonical_path(&abs).map_err(|e| {
            io_diag(
                write_code,
                path,
                format!("Cannot resolve output path '{}': {}", path.display(), e),
            )
        })?;
        let id = file_id(&abs).map_err(|e| {
            io_diag(
                write_code,
                path,
                format!(
                    "Cannot inspect output file identity '{}': {}",
                    path.display(),
                    e
                ),
            )
        })?;
        if id.links > 1 {
            return Err(protected_diag(
                path,
                format!(
                    "Refusing to overwrite hardlinked output file '{}' (link count {})",
                    path.display(),
                    id.links
                ),
            ));
        }
        if canon
            .strip_prefix(root_canon)
            .map(is_protected_path)
            .unwrap_or(false)
        {
            return Err(protected_diag(
                path,
                format!(
                    "Refusing to overwrite protected project file '{}' (resolved as '{}')",
                    path.display(),
                    canon.display()
                ),
            ));
        }
        (canon, true)
    } else {
        let canon = canonical_candidate(&abs).map_err(|e| {
            io_diag(
                write_code,
                path,
                format!("Cannot resolve parent of '{}': {}", path.display(), e),
            )
        })?;
        if canon
            .strip_prefix(root_canon)
            .map(is_protected_path)
            .unwrap_or(false)
        {
            return Err(protected_diag(
                path,
                format!(
                    "Refusing to overwrite protected project file '{}' (resolved as '{}')",
                    path.display(),
                    canon.display()
                ),
            ));
        }
        (canon, false)
    };
    let rel = canonical.strip_prefix(root_canon).map_err(|_| {
        protected_diag(
            path,
            format!(
                "Refusing output path '{}' outside the project directory",
                path.display()
            ),
        )
    })?;
    let in_backup = rel.components().any(|c| {
        matches!(c, Component::Normal(n) if n.to_string_lossy().eq_ignore_ascii_case(BACKUP_DIR))
    });
    if rel.as_os_str().is_empty() || in_backup {
        return Err(protected_diag(
            path,
            format!(
                "Refusing output path '{}' inside or equal to .prism_backup",
                path.display()
            ),
        ));
    }
    let relative = rel.to_path_buf();
    Ok(SafeTarget {
        lexical: abs,
        canonical,
        existing,
        relative,
    })
}
