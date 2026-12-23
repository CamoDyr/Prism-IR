#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use prism::diagnostics::Diagnostic;

const BIN: &str = env!("CARGO_BIN_EXE_prism");

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn tmp_path(name: &str) -> PathBuf {
    let dir = root().join("target").join("test-tmp");
    fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

pub fn write_tmp(name: &str, content: &str) -> PathBuf {
    let p = tmp_path(name);
    fs::write(&p, content).unwrap();
    p
}

pub fn prism(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(root())
        .output()
        .expect("run prism");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).to_string(),
    )
}

pub fn fn_with(body: &str) -> String {
    format!(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) {})",
        body
    )
}

pub fn error_codes(src: &str) -> Vec<Diagnostic> {
    let errs = match prism::compile_source(src) {
        Ok(_) => panic!("expected compile error for source:\n{}", src),
        Err(e) => e,
    };
    assert!(!errs.is_empty());
    for e in &errs {
        assert!(!e.code.trim().is_empty());
        assert!(!e.node.trim().is_empty());
        assert!(!e.message.trim().is_empty());
        assert!(!e.hint.trim().is_empty());
        assert!(e.line >= 1 && e.col >= 1);
    }
    errs
}

pub fn has_code(src: &str, code: &str) {
    let errs = error_codes(src);
    assert!(
        errs.iter().any(|e| e.code == code),
        "expected {} in {:?} for source:\n{}",
        code,
        errs.iter().map(|e| &e.code).collect::<Vec<_>>(),
        src
    );
}
