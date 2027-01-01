//! Filesystem operation runtime fragments emitted by `codegen_fs`.
//!
//! Writes are quota-checked and atomic (same-directory temp file + rename), so
//! a hardlinked destination name is replaced rather than truncating the shared
//! inode. Reads are bounded before allocation. The v1.0 Rust backend reuses
//! these fragments; `str` values are `Cow<'static, str>`, never leaked.
//!
//! Hardlink policy: `write-file` atomically replaces the sandbox name on every
//! backend, so the outside target is never modified. On Unix (and for generated
//! Python on every platform, via `st_nlink`) `read-file`, `file-exists`, and
//! `append-file` reject hardlinked files before reading, so outside content is
//! never copied into the sandbox. That rejection uses the Unix `nlink` count.
//! WAIVED RESIDUAL (Windows generated Rust): safe `std` exposes no hardlink
//! count on Windows (`number_of_links` is unstable and FFI would need `unsafe`,
//! which generated code forbids), so Windows Rust read/exists/append cannot
//! distinguish a hardlink and may read or copy the hardlinked content; atomic
//! rename still guarantees the outside target is never modified. Generated
//! Python rejects hardlinked read/exists/append on every platform via
//! `st_nlink`, and its `write-file` likewise atomically replaces the name and
//! returns true. Tests encode the Windows-Rust residual explicitly instead of
//! claiming full parity.

pub(crate) const ATOMIC_WRITE: &str = r#"static PRISM_FS_TMP_SEQ: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn prism_fs_validate_parent(root: &std::path::Path, parent: &std::path::Path) -> bool {
    let Ok(rel) = parent.strip_prefix(root) else { return false; };
    let mut probe = root.to_path_buf();
    for comp in rel.components() {
        let std::path::Component::Normal(part) = comp else { return false; };
        if prism_sandbox_component_rejected(&part.to_string_lossy()) {
            return false;
        }
        probe.push(part);
        match std::fs::symlink_metadata(&probe) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() && !prism_fs_is_reparse(&meta) => {}
            Ok(_) => return false,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if std::fs::create_dir(&probe).is_err() {
                    match std::fs::symlink_metadata(&probe) {
                        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() && !prism_fs_is_reparse(&meta) => {}
                        _ => return false,
                    }
                }
            }
            Err(_) => return false,
        }
    }
    let Ok(real) = std::fs::canonicalize(parent) else { return false; };
    if !real.starts_with(root) {
        return false;
    }
    if let Ok(resolved_rel) = real.strip_prefix(root) {
        for comp in resolved_rel.components() {
            if let std::path::Component::Normal(name) = comp {
                if prism_sandbox_component_rejected(&name.to_string_lossy()) {
                    return false;
                }
            }
        }
    }
    true
}

fn prism_fs_destination_blocked(path: &std::path::Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) || meta.is_dir(),
        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
    }
}

fn prism_fs_atomic_write(path: &std::path::Path, bytes: &[u8]) -> bool {
    use std::io::Write;
    let Some(parent) = path.parent() else { return false; };
    let Some(name) = path.file_name() else { return false; };
    let Ok(root) = prism_sandbox_root() else { return false; };
    if prism_fs_destination_blocked(path) || !prism_fs_validate_parent(&root, parent) {
        return false;
    }
    for _ in 0..64 {
        let seq = PRISM_FS_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut tmp_name = std::ffi::OsString::from(".prism_tmp_");
        tmp_name.push(seq.to_string());
        tmp_name.push("_");
        tmp_name.push(name);
        let tmp = parent.join(tmp_name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match options.open(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        };
        if file.write_all(bytes).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        drop(file);
        if prism_fs_destination_blocked(path) || !prism_fs_validate_parent(&root, parent) {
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

pub(crate) const READ_FILE: &str = r#"pub fn prism_read_file(rel: impl std::convert::AsRef<str>) -> std::borrow::Cow<'static, str> {
    use std::io::Read;
    let rel: &str = rel.as_ref();
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return std::borrow::Cow::Borrowed(""),
    };
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(_) => return std::borrow::Cow::Borrowed(""),
    };
    let meta = match file.metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= PRISM_MAX_FILE_BYTES as u64 => meta,
        _ => return std::borrow::Cow::Borrowed(""),
    };
    #[cfg(unix)]
    {
        if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
            return std::borrow::Cow::Borrowed("");
        }
    }
    let mut data = Vec::new();
    if file
        .take(PRISM_MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .is_err()
        || data.len() > PRISM_MAX_FILE_BYTES
    {
        return std::borrow::Cow::Borrowed("");
    }
    match String::from_utf8(data) {
        Ok(text) => std::borrow::Cow::Owned(text),
        Err(_) => std::borrow::Cow::Borrowed(""),
    }
}
"#;

pub(crate) const WRITE_FILE: &str = r#"pub fn prism_write_file(rel: impl std::convert::AsRef<str>, content: impl std::convert::AsRef<str>) -> bool {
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
    if prism_fs_destination_blocked(&path) {
        return false;
    }
    if !prism_fs_reserve_write(bytes.len()) {
        return false;
    }
    prism_fs_atomic_write(&path, bytes)
}
"#;

pub(crate) const APPEND_FILE: &str = r#"pub fn prism_append_file(rel: impl std::convert::AsRef<str>, content: impl std::convert::AsRef<str>) -> bool {
    use std::io::Read;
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
    let exists = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() && !prism_fs_is_reparse(&meta) => {
            if meta.len() > PRISM_MAX_FILE_BYTES as u64 {
                return false;
            }
            true
        }
        Ok(_) => return false,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return false,
    };
    let mut data = Vec::new();
    if exists {
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(_) => return false,
        };
        let meta = match file.metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= PRISM_MAX_FILE_BYTES as u64 => meta,
            _ => return false,
        };
        // Reject hardlinks before reading any existing content, so append can
        // never copy an outside/protected file into the sandbox. This also
        // covers empty appends. Safe std on Windows exposes no hardlink
        // count; that residual is documented in the compiler source.
        #[cfg(unix)]
        {
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                return false;
            }
        }
        if extra.is_empty() {
            // Validated no-op: no rewrite, no quota charge.
            return true;
        }
        if file
            .take(PRISM_MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .is_err()
            || data.len() > PRISM_MAX_FILE_BYTES
        {
            return false;
        }
    } else if extra.is_empty() {
        return prism_fs_atomic_write(&path, &[]);
    }
    if data.len() + extra.len() > PRISM_MAX_FILE_BYTES {
        return false;
    }
    // Append rewrites the whole file atomically; charge the full physical
    // rewritten length against the total write quota.
    if !prism_fs_reserve_write(data.len() + extra.len()) {
        return false;
    }
    data.extend_from_slice(extra);
    prism_fs_atomic_write(&path, &data)
}
"#;

pub(crate) const FILE_EXISTS: &str = r#"pub fn prism_file_exists(rel: impl std::convert::AsRef<str>) -> bool {
    let rel: &str = rel.as_ref();
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    let Ok(meta) = std::fs::symlink_metadata(&path) else { return false; };
    if !meta.is_file() || meta.file_type().is_symlink() || prism_fs_is_reparse(&meta) {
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
