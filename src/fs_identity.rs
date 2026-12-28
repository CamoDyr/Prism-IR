//! Std-only filesystem identity, reparse-point and Windows path-alias helpers.
//!
//! Used by protected-output guards, `prism undo` validation and MCP sandbox TOCTOU
//! checks. Generated Prism-IR Rust never calls this module; only the compiler/MCP does.

use std::io;
use std::path::{Component, Path, PathBuf};

pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId {
    pub volume_serial: u64,
    pub file_index_high: u64,
    pub file_index_low: u64,
    pub links: u64,
}

impl FileId {
    pub fn same_object(&self, other: &FileId) -> bool {
        self.volume_serial == other.volume_serial
            && self.file_index_high == other.file_index_high
            && self.file_index_low == other.file_index_low
    }
}

/// Raw user-supplied path starts with a UNC or Win32 device prefix (`\\`, `//`).
pub fn raw_unc_or_device_prefix(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with("\\\\") || text.starts_with("//")
}

/// True for Windows reserved device basenames (`CON`, `NUL`, `COM1`.., with or without extension).
pub fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("");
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

/// Find lexical path-name hazards: trailing dot/space, ADS colon, reserved device name, or `..`.
pub fn lexical_path_hazard(path: &Path) -> Option<String> {
    for comp in path.components() {
        match comp {
            Component::Normal(name) => {
                let text = name.to_string_lossy();
                if text.contains(':') {
                    return Some("alternate data stream / colon".to_string());
                }
                if text.ends_with('.') || text.ends_with(' ') {
                    return Some("trailing dot or space".to_string());
                }
                if is_reserved_device_name(&text) {
                    return Some("Windows reserved device name".to_string());
                }
            }
            Component::ParentDir => return Some("parent directory traversal".to_string()),
            _ => {}
        }
    }
    None
}

/// True when `path` itself is a symlink/junction/reparse point, without following it.
pub fn is_reparse_point(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => metadata_is_reparse(&meta),
        Err(_) => false,
    }
}

/// True when any existing prefix of `path` (including the path itself) is a reparse point.
pub fn path_contains_reparse_point(path: &Path) -> bool {
    let mut prefix = PathBuf::new();
    for comp in path.components() {
        prefix.push(comp.as_os_str());
        match std::fs::symlink_metadata(&prefix) {
            Ok(meta) if metadata_is_reparse(&meta) => return true,
            Ok(_) => {}
            Err(_) => continue,
        }
    }
    false
}

#[cfg(windows)]
fn metadata_is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn metadata_is_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Identity of an existing file/directory: volume serial, file index and hardlink count.
#[cfg(windows)]
pub fn file_id(path: &Path) -> io::Result<FileId> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ByHandleFileInformation {
        attributes: u32,
        creation_low: u32,
        creation_high: u32,
        access_low: u32,
        access_high: u32,
        write_low: u32,
        write_high: u32,
        volume_serial: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn GetFileInformationByHandle(
            handle: *mut c_void,
            info: *mut ByHandleFileInformation,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const INVALID_HANDLE_VALUE: *mut c_void = usize::MAX as *mut c_void;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0x80, // FILE_READ_ATTRIBUTES
            0x7,  // FILE_SHARE_READ | WRITE | DELETE
            std::ptr::null(),
            3,           // OPEN_EXISTING
            0x0200_0000, // FILE_FLAG_BACKUP_SEMANTICS (directories)
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut raw = ByHandleFileInformation {
        attributes: 0,
        creation_low: 0,
        creation_high: 0,
        access_low: 0,
        access_high: 0,
        write_low: 0,
        write_high: 0,
        volume_serial: 0,
        size_high: 0,
        size_low: 0,
        links: 0,
        index_high: 0,
        index_low: 0,
    };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut raw) };
    let err = io::Error::last_os_error();
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 {
        return Err(err);
    }
    Ok(FileId {
        volume_serial: raw.volume_serial as u64,
        file_index_high: raw.index_high as u64,
        file_index_low: raw.index_low as u64,
        links: raw.links as u64,
    })
}

#[cfg(not(windows))]
pub fn file_id(path: &Path) -> io::Result<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path)?;
        return Ok(FileId {
            volume_serial: meta.dev(),
            file_index_high: 0,
            file_index_low: meta.ino(),
            links: meta.nlink(),
        });
    }
    #[allow(unreachable_code)]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "file identity unavailable on this platform",
    ))
}

/// Final canonical path after resolving 8.3 aliases, junctions and symlinks.
pub fn canonical_path(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}
