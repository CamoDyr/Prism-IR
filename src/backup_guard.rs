//! Atomic output writing with pre-validation of every output and manifest path.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::backup_alias::validate_no_alias;
use super::backup_path::{validate_target, SafeTarget};
use super::backup_snapshot::{create_snapshot, prune_runs, remove_snapshot};
use super::io_diag;
use crate::diagnostics::Diagnostic;
use crate::fs_identity::canonical_path;

fn stage_temp(target: &Path, bytes: &[u8], write_code: &str) -> Result<PathBuf, Diagnostic> {
    let parent = target.parent().ok_or_else(|| {
        io_diag(
            write_code,
            target,
            format!("Output path '{}' has no parent directory", target.display()),
        )
    })?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let pid = std::process::id();
    let mut counter = 0u32;
    loop {
        let tmp = parent.join(format!(".{}.prism_tmp_{}_{}", name, pid, counter));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(mut file) => {
                let result = file.write_all(bytes).and_then(|_| file.sync_all());
                drop(file);
                if let Err(e) = result {
                    let _ = fs::remove_file(&tmp);
                    return Err(io_diag(
                        write_code,
                        target,
                        format!(
                            "Failed to write generated output '{}': {}",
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
                    return Err(io_diag(
                        write_code,
                        target,
                        format!(
                            "Failed to create temporary output for '{}': too many collisions",
                            target.display()
                        ),
                    ));
                }
            }
            Err(e) => {
                return Err(io_diag(
                    write_code,
                    target,
                    format!(
                        "Failed to write generated output '{}': {}",
                        target.display(),
                        e
                    ),
                ))
            }
        }
    }
}

fn preflight_targets(targets: &[SafeTarget], write_code: &str) -> Result<(), Diagnostic> {
    for target in targets {
        let parent = target.lexical.parent().ok_or_else(|| {
            io_diag(
                write_code,
                &target.lexical,
                format!(
                    "Output path '{}' has no parent directory",
                    target.lexical.display()
                ),
            )
        })?;
        let meta = fs::metadata(parent).map_err(|e| {
            io_diag(
                write_code,
                &target.lexical,
                format!(
                    "Output directory '{}' does not exist or is not accessible: {}",
                    parent.display(),
                    e
                ),
            )
        })?;
        if !meta.is_dir() {
            return Err(io_diag(
                write_code,
                &target.lexical,
                format!("Output directory '{}' is not a directory", parent.display()),
            ));
        }
        if target.existing {
            let meta = fs::symlink_metadata(&target.lexical).map_err(|e| {
                io_diag(
                    write_code,
                    &target.lexical,
                    format!(
                        "Cannot inspect output file '{}': {}",
                        target.lexical.display(),
                        e
                    ),
                )
            })?;
            if !meta.is_file() || meta.permissions().readonly() {
                return Err(io_diag(
                    write_code,
                    &target.lexical,
                    format!(
                        "Output file '{}' is not a writable regular file; refusing to overwrite it",
                        target.lexical.display()
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn rollback(applied: &[(usize, &SafeTarget)], run_dir: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    for (idx, target) in applied.iter().rev() {
        if target.existing {
            let payload = run_dir.join(format!("file-{}", idx));
            let staged = fs::read(&payload)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    stage_temp(&target.lexical, &bytes, "E_BACKUP").map_err(|d| d.message)
                });
            match staged {
                Ok(tmp) => {
                    if let Err(e) = fs::rename(&tmp, &target.lexical) {
                        let _ = fs::remove_file(&tmp);
                        errors.push(format!(
                            "cannot restore '{}': {}",
                            target.lexical.display(),
                            e
                        ));
                    }
                }
                Err(e) => errors.push(format!(
                    "cannot restore '{}': {}",
                    target.lexical.display(),
                    e
                )),
            }
        } else if let Err(e) = fs::remove_file(&target.lexical) {
            if e.kind() != io::ErrorKind::NotFound {
                errors.push(format!(
                    "cannot remove '{}': {}",
                    target.lexical.display(),
                    e
                ));
            }
        }
    }
    errors
}

pub(super) fn write_outputs_code_reserved(
    files: &[(&Path, &[u8])],
    reserved: &[PathBuf],
    force: bool,
    write_code: &str,
) -> Result<(), Diagnostic> {
    let cwd = std::env::current_dir().map_err(|e| {
        io_diag(
            "E_BACKUP",
            Path::new("."),
            format!("Cannot determine current directory: {}", e),
        )
    })?;
    let root_canon = canonical_path(&cwd).map_err(|e| {
        io_diag(
            "E_BACKUP",
            &cwd,
            format!("Cannot resolve project directory: {}", e),
        )
    })?;
    let mut targets: Vec<SafeTarget> = Vec::with_capacity(files.len());
    for (path, _) in files {
        targets.push(validate_target(path, force, &root_canon, write_code, &cwd)?);
    }
    validate_no_alias(&targets, reserved, &cwd)?;
    preflight_targets(&targets, write_code)?;
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(files.len());
    for ((_, bytes), target) in files.iter().zip(targets.iter()) {
        match stage_temp(&target.lexical, bytes, write_code) {
            Ok(tmp) => staged.push((tmp, target.lexical.clone())),
            Err(d) => {
                for (tmp, _) in &staged {
                    let _ = fs::remove_file(tmp);
                }
                return Err(d);
            }
        }
    }
    let (backup_dir, run_dir) = match create_snapshot(&cwd, &root_canon, &targets) {
        Ok(v) => v,
        Err(d) => {
            for (tmp, _) in &staged {
                let _ = fs::remove_file(tmp);
            }
            return Err(d);
        }
    };
    let mut applied: Vec<(usize, &SafeTarget)> = Vec::new();
    for (i, (tmp, target)) in staged.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, target) {
            let _ = fs::remove_file(tmp);
            for (rest, _) in staged.iter().skip(i + 1) {
                let _ = fs::remove_file(rest);
            }
            let rollback_errors = rollback(&applied, &run_dir);
            let mut msg = format!(
                "Failed to write generated output '{}': {}",
                target.display(),
                e
            );
            if rollback_errors.is_empty() {
                if let Err(e) = remove_snapshot(&run_dir) {
                    msg.push_str(&format!(
                        "; snapshot cleanup failed ({}); snapshot retained at '{}'",
                        e,
                        run_dir.display()
                    ));
                }
            } else {
                msg.push_str(&format!(
                    "; rollback incomplete ({}); snapshot retained at '{}'",
                    rollback_errors.join("; "),
                    run_dir.display()
                ));
            }
            return Err(io_diag(write_code, target, msg));
        }
        applied.push((i, &targets[i]));
    }
    let prune_errors = prune_runs(&backup_dir, &root_canon);
    if !prune_errors.is_empty() {
        return Err(io_diag(
            "E_BACKUP",
            &backup_dir,
            format!(
                "Outputs were written, but snapshot cleanup failed ({}); retained snapshot state under '{}'",
                prune_errors.join("; "),
                backup_dir.display()
            ),
        ));
    }
    Ok(())
}
