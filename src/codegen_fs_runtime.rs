//! Sandbox root/path runtime fragments emitted by `codegen_fs`.
//!
//! The same fragments are reused by the v1.0 Rust backend so legacy and v1.0
//! generated programs share one filesystem trust boundary. Sandbox failures are
//! reported through `Result`, `false`, or an empty string; helpers never use
//! `expect`, `panic!`, or `unsafe`.

pub(crate) const FS_LIMITS: &str = r#"const PRISM_MAX_FILE_BYTES: usize = 1_048_576;
const PRISM_MAX_TOTAL_WRITE_BYTES: u64 = 5_242_880;
static PRISM_TOTAL_WRITTEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn prism_fs_reserve_write(bytes: usize) -> bool {
    use std::sync::atomic::Ordering;
    let Ok(amount) = u64::try_from(bytes) else { return false; };
    let mut used = PRISM_TOTAL_WRITTEN.load(Ordering::SeqCst);
    loop {
        let Some(total) = used.checked_add(amount) else { return false; };
        if total > PRISM_MAX_TOTAL_WRITE_BYTES {
            return false;
        }
        match PRISM_TOTAL_WRITTEN.compare_exchange_weak(used, total, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(actual) => used = actual,
        }
    }
}
"#;

pub(crate) const SANDBOX_ROOT: &str = r#"fn prism_fs_is_reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn prism_sandbox_root() -> Result<std::path::PathBuf, &'static str> {
    let cwd = std::env::current_dir().map_err(|_| "sandbox cwd")?;
    let cwd_real = std::fs::canonicalize(&cwd).map_err(|_| "sandbox cwd canonicalize")?;
    let root = cwd.join("sandbox");
    match std::fs::symlink_metadata(&root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) || !meta.is_dir() {
                return Err("Sandbox root rejected");
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if let Err(create_err) = std::fs::create_dir(&root) {
                if create_err.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err("sandbox create");
                }
                let meta = std::fs::symlink_metadata(&root).map_err(|_| "sandbox root inspect")?;
                if meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) || !meta.is_dir() {
                    return Err("Sandbox root rejected");
                }
            }
        }
        Err(_) => return Err("sandbox root inspect"),
    }
    let real = std::fs::canonicalize(&root).map_err(|_| "sandbox canonicalize")?;
    if !real.starts_with(&cwd_real) || real == cwd_real {
        return Err("Sandbox root rejected");
    }
    Ok(real)
}
"#;

pub(crate) const SANDBOX_PATH: &str = r#"fn prism_sandbox_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5"
            | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4"
            | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

fn prism_sandbox_protected(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "cargo.toml"
            | "package.json"
            | "prism-tools.json"
            | ".ssh"
            | ".git"
            | ".prism_backup"
            | ".prism_mcp"
    ) || low.starts_with(".env")
        || low.ends_with(".pem")
}

fn prism_sandbox_component_rejected(name: &str) -> bool {
    name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
        // Windows 8.3 short names (`CARGOT~1.TOM`, `CA8A3~1.TOM`) can alias a
        // protected name on case/8.3-sensitive lookups, so reject the `~` form.
        || name.contains('~')
        || prism_sandbox_reserved(name)
        || prism_sandbox_protected(name)
}

fn prism_sandbox_path(rel: &str) -> Result<std::path::PathBuf, &'static str> {
    use std::path::PathBuf;
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.ends_with('/')
        || rel.contains('\\')
        || rel.contains(':')
        || rel.contains('\0')
    {
        return Err("Sandbox path rejected");
    }
    let root = prism_sandbox_root()?;
    let mut clean = PathBuf::new();
    for part in rel.split('/') {
        if prism_sandbox_component_rejected(part) {
            return Err("Sandbox path rejected");
        }
        clean.push(part);
    }
    if clean.as_os_str().is_empty() {
        return Err("Sandbox path rejected");
    }
    let candidate = root.join(&clean);
    let mut probe = root.clone();
    for part in &clean {
        probe.push(part);
        match std::fs::symlink_metadata(&probe) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) {
                    return Err("Sandbox escape rejected");
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Sandbox path rejected"),
        }
    }
    let mut ancestor = candidate.as_path();
    while !ancestor.exists() {
        ancestor = match ancestor.parent() {
            Some(parent) => parent,
            None => return Err("Sandbox path rejected"),
        };
    }
    let real = std::fs::canonicalize(ancestor).map_err(|_| "sandbox ancestor canonicalize")?;
    if !real.starts_with(&root) {
        return Err("Sandbox escape rejected");
    }
    if let Ok(resolved_rel) = real.strip_prefix(&root) {
        for comp in resolved_rel.components() {
            if let std::path::Component::Normal(name) = comp {
                if prism_sandbox_component_rejected(&name.to_string_lossy()) {
                    return Err("Sandbox path rejected");
                }
            }
        }
    }
    let suffix = candidate
        .strip_prefix(ancestor)
        .map_err(|_| "Sandbox path rejected")?;
    if suffix.as_os_str().is_empty() {
        Ok(real)
    } else {
        Ok(real.join(suffix))
    }
}
"#;
