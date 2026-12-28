//! Atomic output writing with pre-validation of every output and manifest path.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::backup_path::{validate_target, SafeTarget};
use super::backup_snapshot::{create_snapshot, prune_runs};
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

pub(super) fn write_outputs_code(
    files: &[(&Path, &[u8])],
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
    let backup_dir = create_snapshot(&cwd, &root_canon, &targets)?;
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
    for (i, (tmp, target)) in staged.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, target) {
            let _ = fs::remove_file(tmp);
            for (rest, _) in staged.iter().skip(i + 1) {
                let _ = fs::remove_file(rest);
            }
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
    }
    prune_runs(&backup_dir, &root_canon);
    Ok(())
}
