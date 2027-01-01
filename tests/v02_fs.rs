//! Integration tests for Prism-IR v0.2 filesystem capabilities and sandbox runtime.

mod common;

use std::fs;
use std::process::Command;

use common::{has_code, root, tmp_path, write_tmp};

fn compile_and_run(name: &str, src: &str) -> std::process::Output {
    let c = prism::compile_source(src).expect("source compiles");
    assert!(c.rust.starts_with("#![forbid(unsafe_code)]\n"));
    assert!(!c.rust.contains("unsafe {"));
    assert!(!c.rust.contains("std::process"));
    let rs = write_tmp(&format!("{}.rs", name), &c.rust);
    let exe = tmp_path(&format!("{}_tests.exe", name));
    let build = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        build.status.success(),
        "rustc failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    Command::new(&exe)
        .current_dir(root())
        .output()
        .expect("run generated tests")
}

fn prepare_fixture() {
    let dir = root().join("sandbox").join("verify_fixtures");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("note.txt"), "hello prism").unwrap();
}

#[test]
fn fs_fixtures_compile_and_generated_tests_pass() {
    prepare_fixture();
    for name in ["fs_write_actions", "fs_read_actions"] {
        let src = fs::read_to_string(
            root()
                .join("fixtures")
                .join("valid")
                .join(format!("{}.prism", name)),
        )
        .unwrap();
        let out = compile_and_run(&format!("it_v02_{}", name), &src);
        assert!(
            out.status.success(),
            "{} tests failed:\n{}\n{}",
            name,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let text = fs::read_to_string(
            root()
                .join("sandbox")
                .join(if name.starts_with("fs_write") {
                    "notes"
                } else {
                    "verify_fixtures"
                })
                .join(if name.starts_with("fs_write") {
                    "out.txt"
                } else {
                    "note.txt"
                }),
        )
        .unwrap();
        assert_eq!(text, "hello prism");
    }
    let generated = prism::compile_source(
        &fs::read_to_string(root().join("fixtures/valid/fs_write_actions.prism")).unwrap(),
    )
    .unwrap();
    assert!(generated.rust.contains("prism_sandbox_path"));
    assert!(generated.rust.contains("prism_fs_atomic_write"));
    assert!(generated.rust.contains("prism_write_file"));
    assert!(generated.rust.contains("prism_append_file"));
    assert!(!generated.rust.contains("prism_read_file"));
    assert!(!generated.rust.contains("prism_file_exists"));
    assert!(!generated.rust.contains("#[allow(dead_code)]"));
    assert!(!generated.rust.contains(".expect("));
    assert!(!generated.rust.contains("panic!"));
    let read_gen = prism::compile_source(
        &fs::read_to_string(root().join("fixtures/valid/fs_read_actions.prism")).unwrap(),
    )
    .unwrap();
    assert!(read_gen.rust.contains("prism_read_file"));
    assert!(read_gen.rust.contains("prism_file_exists"));
    assert!(!read_gen.rust.contains("prism_write_file"));
    assert!(!read_gen.rust.contains("prism_append_file"));
    assert!(!read_gen.rust.contains(".expect("));
    assert!(!read_gen.rust.contains("panic!"));
    let pure =
        prism::compile_source(&fs::read_to_string(root().join("examples/accuracy.prism")).unwrap())
            .unwrap();
    assert!(!pure.rust.contains("prism_sandbox"));
    assert!(!pure.rust.contains("std::fs"));
}

#[test]
fn fs_helpers_are_emitted_only_for_used_forms() {
    let write_only = prism::compile_source(
        r#"
(fn save ((text str)) -> bool
  (cap fs_write)
  (pre (!= text ""))
  (post true)
  (example (text "x") => true)
  (write-file "notes/write_only.txt" text))
"#,
    )
    .unwrap();
    assert!(write_only.rust.contains("prism_write_file"));
    assert!(!write_only.rust.contains("prism_read_file"));
    assert!(!write_only.rust.contains("prism_append_file"));
    assert!(!write_only.rust.contains("prism_file_exists"));
    assert!(!write_only.rust.contains("#[allow(dead_code)]"));
    assert!(!write_only.rust.contains(".expect("));
    assert!(!write_only.rust.contains("panic!"));
    let exists_only = prism::compile_source(
        r#"
(fn has ((path str)) -> bool
  (cap fs_read)
  (pre true)
  (post true)
  (example (path "verify_fixtures/note.txt") => true)
  (file-exists path))
"#,
    )
    .unwrap();
    assert!(exists_only.rust.contains("prism_file_exists"));
    assert!(!exists_only.rust.contains("prism_read_file"));
    assert!(!exists_only.rust.contains("prism_write_file"));
    assert!(!exists_only.rust.contains(".expect("));
    assert!(!exists_only.rust.contains("panic!"));
}

#[test]
fn fs_escape_is_rejected_without_panicking() {
    let probe = "prism_v02_escape_probe_9f3.txt";
    let outside = root().parent().expect("repo parent").join(probe);
    assert!(!outside.exists(), "unexpected probe file present");
    let src = format!(
        r#"
(fn bad_write ((path str)) -> bool
  (cap fs_write)
  (pre true)
  (post true)
  (example (path "../{probe}") => false)
  (write-file path "x"))

(fn bad_read ((path str)) -> str
  (cap fs_read)
  (pre true)
  (post true)
  (example (path "../{probe}") => "")
  (read-file path))

(fn missing_read () -> str
  (cap fs_read)
  (pre true)
  (post true)
  (example => "")
  (read-file "verify_fixtures/does_not_exist.txt"))
"#
    );
    let out = compile_and_run("it_v02_escape", &src);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{}", combined);
    assert!(!combined.contains("panicked"), "{}", combined);
    assert!(
        !outside.exists(),
        "escape probe was written outside sandbox"
    );
}

#[test]
fn fs_capabilities_are_enforced_per_form() {
    let read_none = r#"(fn f () -> str (cap none) (pre true) (post true) (example => "x") (read-file "a.txt"))"#;
    has_code(read_none, "E_CAP_DENIED");
    let write_read = r#"(fn f () -> bool (cap fs_read) (pre true) (post true) (example => true) (write-file "a.txt" "x"))"#;
    has_code(write_read, "E_CAP_DENIED");
    let contract_io = r#"(fn f () -> bool (cap fs_read) (pre (file-exists "a.txt")) (post true) (example => true) true)"#;
    has_code(contract_io, "E_CAP_DENIED");
    let wrong_path =
        r#"(fn f () -> str (cap fs_read) (pre true) (post true) (example => "x") (read-file 1))"#;
    has_code(wrong_path, "E_LITERAL");
}
