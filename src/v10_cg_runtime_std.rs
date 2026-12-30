//! Standard-library v10 Rust runtime additions (I/O, deterministic panics).

pub const RUNTIME_STD: &str = r#"
pub fn prism_panic(e: PrismError) -> ! {
    match e {
        PrismError::Overflow => panic!("Prism-IR overflow"),
        PrismError::DivisionByZero => panic!("Prism-IR division by zero"),
        PrismError::FuelExhausted => panic!("Prism-IR fuel exhausted"),
        PrismError::DepthExceeded => panic!("Prism-IR call depth exceeded"),
        PrismError::Precondition => panic!("Prism-IR precondition failed"),
        PrismError::Postcondition => panic!("Prism-IR postcondition failed"),
    }
}

fn prism_is_protected(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == "cargo.toml"
        || low == "package.json"
        || low == "prism-tools.json"
        || low.starts_with(".env")
        || low.ends_with(".pem")
        || low == ".ssh"
        || low == ".git"
}

fn prism_safe_path(path: &str) -> Option<std::path::PathBuf> {
    if path.is_empty() || path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return None;
    }
    let mut out = std::path::PathBuf::from("sandbox");
    for comp in std::path::Path::new(path).components() {
        match comp {
            std::path::Component::Normal(part) => {
                let s = part.to_string_lossy();
                if prism_is_protected(&s) {
                    return None;
                }
                out.push(part);
            }
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

pub fn prism_read_file(path: &str) -> &'static str {
    let Some(p) = prism_safe_path(path) else { return ""; };
    match std::fs::read_to_string(&p) {
        Ok(s) if s.len() <= 1_048_576 => Box::leak(s.into_boxed_str()),
        _ => "",
    }
}

pub fn prism_write_file(path: &str, content: &str, append: bool) -> bool {
    let Some(p) = prism_safe_path(path) else { return false; };
    if let Some(parent) = p.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    if append {
        use std::io::Write;
        match std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            Ok(mut f) => f.write_all(content.as_bytes()).is_ok(),
            Err(_) => false,
        }
    } else {
        std::fs::write(&p, content.as_bytes()).is_ok()
    }
}

pub fn prism_file_exists(path: &str) -> bool {
    match prism_safe_path(path) {
        Some(p) => p.is_file(),
        None => false,
    }
}
"#;
