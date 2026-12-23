//! Runtime helper source fragments emitted by `codegen_fs` for v0.2 I/O forms.
//!
//! Sandbox failures are reported through `Result`, `false`, or an empty string; helpers never
//! use `expect`, `panic!`, or `unsafe`.

pub(crate) const SANDBOX_ROOT: &str = r#"fn prism_sandbox_root() -> Result<std::path::PathBuf, &'static str> {
    let cwd = std::env::current_dir().map_err(|_| "sandbox cwd")?;
    let root = cwd.join("sandbox");
    std::fs::create_dir_all(&root).map_err(|_| "sandbox create")?;
    std::fs::canonicalize(&root).map_err(|_| "sandbox canonicalize")
}
"#;

pub(crate) const SANDBOX_PATH: &str = r#"fn prism_sandbox_path(rel: &str) -> Result<std::path::PathBuf, &'static str> {
    use std::path::{Component, Path, PathBuf};
    if rel.is_empty() || rel.contains('\\') {
        return Err("Sandbox path rejected");
    }
    let root = prism_sandbox_root()?;
    let mut clean = PathBuf::new();
    let mut count = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) if !part.is_empty() => {
                clean.push(part);
                count += 1;
            }
            _ => return Err("Sandbox path rejected"),
        }
    }
    if count == 0 {
        return Err("Sandbox path rejected");
    }
    let candidate = root.join(&clean);
    let mut probe = root.clone();
    for part in &clean {
        probe.push(part);
        if let Ok(meta) = std::fs::symlink_metadata(&probe) {
            if meta.file_type().is_symlink() {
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

pub(crate) const READ_FILE: &str = r#"fn prism_read_file(rel: &str) -> &'static str {
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return "",
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => return "",
    };
    Box::leak(text.into_boxed_str())
}
"#;

pub(crate) const WRITE_FILE: &str = r#"fn prism_write_file(rel: &str, content: &str) -> bool {
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, content.as_bytes()).is_ok()
}
"#;

pub(crate) const APPEND_FILE: &str = r#"fn prism_append_file(rel: &str, content: &str) -> bool {
    use std::io::Write;
    let path = match prism_sandbox_path(rel) {
        Ok(path) => path,
        Err(_) => return false,
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        Ok(mut file) => file.write_all(content.as_bytes()).is_ok(),
        Err(_) => false,
    }
}
"#;

pub(crate) const FILE_EXISTS: &str = r#"fn prism_file_exists(rel: &str) -> bool {
    match prism_sandbox_path(rel) {
        Ok(path) => path.is_file(),
        Err(_) => false,
    }
}
"#;
