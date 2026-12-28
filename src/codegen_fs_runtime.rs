//! Runtime helper source fragments emitted by `codegen_fs` for v0.2 I/O forms.
//!
//! Sandbox failures are reported through `Result`, `false`, or an empty string; helpers never
//! use `expect`, `panic!`, or `unsafe`.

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
        match PRISM_TOTAL_WRITTEN.compare_exchange_weak(
            used,
            total,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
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
            std::fs::create_dir(&root).map_err(|_| "sandbox create")?;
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
    let stem = match name.split('.').next() {
        Some(value) => value,
        None => name,
    };
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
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
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || prism_sandbox_reserved(part)
        {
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
        if let Ok(meta) = std::fs::symlink_metadata(&probe) {
            if meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) {
                return Err("Sandbox escape rejected");
            }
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
    Ok(candidate)
}
"#;

pub(crate) const ATOMIC_WRITE: &str = r#"static PRISM_FS_TMP_SEQ: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
fn prism_fs_atomic_write(path: &std::path::Path, bytes: &[u8]) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    let Some(name) = path.file_name() else {
        return false;
    };
    for _ in 0..64 {
        let seq = PRISM_FS_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut tmp_name = std::ffi::OsString::from(".prism_tmp_");
        tmp_name.push(seq.to_string());
        tmp_name.push("_");
        tmp_name.push(name);
        let tmp = parent.join(tmp_name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(&tmp) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        }
        if std::fs::write(&tmp, bytes).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        return true;
    }
    false
}
"#;

pub(crate) const READ_FILE: &str = r#"fn prism_read_file(rel: impl std::convert::AsRef<str>) -> std::borrow::Cow<'static, str> {
    let rel: &str = rel.as_ref();
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return std::borrow::Cow::Borrowed(""),
    };
    let meta = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= PRISM_MAX_FILE_BYTES as u64 => meta,
        _ => return std::borrow::Cow::Borrowed(""),
    };
    #[cfg(unix)]
    {
        if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
            return std::borrow::Cow::Borrowed("");
        }
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => return std::borrow::Cow::Borrowed(""),
    };
    std::borrow::Cow::Owned(text)
}
"#;

pub(crate) const WRITE_FILE: &str = r#"fn prism_write_file(rel: impl std::convert::AsRef<str>, content: impl std::convert::AsRef<str>) -> bool {
    let rel: &str = rel.as_ref();
    let content: &str = content.as_ref();
    let bytes = content.as_bytes();
    if bytes.len() > PRISM_MAX_FILE_BYTES {
        return false;
    }
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    if !prism_fs_reserve_write(bytes.len()) {
        return false;
    }
    prism_fs_atomic_write(&path, bytes)
}
"#;

pub(crate) const APPEND_FILE: &str = r#"fn prism_append_file(rel: impl std::convert::AsRef<str>, content: impl std::convert::AsRef<str>) -> bool {
    let rel: &str = rel.as_ref();
    let content: &str = content.as_ref();
    let extra = content.as_bytes();
    if extra.len() > PRISM_MAX_FILE_BYTES {
        return false;
    }
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    let existing = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(_) => return false,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return false,
    };
    let Ok(add) = u64::try_from(extra.len()) else {
        return false;
    };
    let Some(new_len) = existing.checked_add(add) else {
        return false;
    };
    if new_len > PRISM_MAX_FILE_BYTES as u64 {
        return false;
    }
    if !prism_fs_reserve_write(extra.len()) {
        return false;
    }
    let mut data = if existing == 0 {
        Vec::new()
    } else {
        match std::fs::read(&path) {
            Ok(data) => data,
            Err(_) => return false,
        }
    };
    data.extend_from_slice(extra);
    prism_fs_atomic_write(&path, &data)
}
"#;

pub(crate) const FILE_EXISTS: &str = r#"fn prism_file_exists(rel: impl std::convert::AsRef<str>) -> bool {
    let rel: &str = rel.as_ref();
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    let Ok(meta) = std::fs::metadata(&path) else { return false; };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
            return false;
        }
    }
    true
}
"#;
