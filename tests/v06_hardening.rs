//! Adversarial integration tests for v0.6 hardening: fuel, call depth, FS limits, taint.

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use common::{error_codes, root, tmp_path, write_tmp};

fn build_generated(name: &str, src: &str) -> PathBuf {
    let c = prism::compile_source(src).unwrap_or_else(|e| panic!("compile failed: {:?}", e));
    let rs = write_tmp(&format!("v06_{}.rs", name), &c.rust);
    let exe = tmp_path(&format!("v06_{}_tests.exe", name));
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc failed for {}:\n{}",
        name,
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

fn run_exact(exe: &PathBuf, test: &str) -> Output {
    Command::new(exe)
        .args(["--exact", test, "--nocapture"])
        .current_dir(root())
        .output()
        .expect("run generated test")
}

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn v06_generated_rust_contains_fuel_and_depth_guards() {
    let src = fs::read_to_string(root().join("examples/accuracy.prism")).unwrap();
    let c = prism::compile_source(&src).unwrap();
    assert!(c.rust.contains("fuel: &mut u64"));
    assert!(c.rust.contains("PRISM_DEFAULT_FUEL: u64 = 100_000"));
    assert!(c.rust.contains("PRISM_MAX_CALL_DEPTH: u32 = 64"));
    assert!(c.rust.contains("PrismCallGuard::enter()"));
    assert!(c.rust.contains("Prism-IR fuel exhausted"));
    assert!(c
        .rust
        .contains("Prism-IR call depth exceeded (max_call_depth = 64)"));
    let loop_src = "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 3) => 3) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc 1)))";
    let lc = prism::compile_source(loop_src).unwrap();
    assert!(lc
        .rust
        .contains("prism_fuel_charge(fuel, \"loop_bounded entry\")"));
    assert!(lc
        .rust
        .contains("prism_fuel_charge(fuel, \"loop_bounded iteration\")"));
}

#[test]
fn v06_adversarial_infinite_recursion_is_rejected_statically() {
    let direct = "(fn loopf ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call loopf n))";
    assert!(error_codes(direct).iter().any(|d| d.code == "E_RECURSION"));
    let mutual = r#"
(fn a ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call b n))
(fn b ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call a n))
"#;
    assert!(error_codes(mutual).iter().any(|d| d.code == "E_RECURSION"));
}

#[test]
fn v06_adversarial_fuel_exhaustion_panics_deterministically() {
    let src = r#"
(fn inc ((x u32)) -> u32
  (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))
(fn burn ((n u32)) -> u32
  (cap none) (pre (<= n 100000)) (post true) (example (n 100000) => 100000)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) (call inc acc)))
"#;
    let exe = build_generated("fuel_burn", src);
    let out = run_exact(&exe, "tests::test_burn_examples");
    assert!(!out.status.success(), "fuel exhaustion must fail the test");
    let text = combined(&out);
    assert!(text.contains("Prism-IR fuel exhausted"), "output: {}", text);
}

#[test]
fn v06_adversarial_call_depth_limit_64_is_enforced() {
    let mut src = String::new();
    for i in 0..65 {
        let body = if i == 64 {
            "x".to_string()
        } else {
            format!("(call step{} x)", i + 1)
        };
        src.push_str(&format!(
            "(fn step{} ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) {})\n",
            i, body
        ));
    }
    let exe = build_generated("depth_chain", &src);
    let ok = run_exact(&exe, "tests::test_step2_examples");
    assert!(
        ok.status.success(),
        "short chain must pass: {}",
        combined(&ok)
    );
    let boundary = run_exact(&exe, "tests::test_step1_examples");
    assert!(
        boundary.status.success(),
        "depth 64 must pass: {}",
        combined(&boundary)
    );
    let out = run_exact(&exe, "tests::test_step0_examples");
    assert!(!out.status.success(), "depth 65 must fail");
    let text = combined(&out);
    assert!(
        text.contains("Prism-IR call depth exceeded (max_call_depth = 64)"),
        "output: {}",
        text
    );
}

#[test]
fn v06_adversarial_sandbox_file_and_total_write_limits() {
    let src = r#"
(fn w ((s str)) -> bool
  (cap fs_write) (pre true) (post true) (example (s "hi") => true)
  (write-file "notes/v06_w.txt" s))
(fn a ((s str)) -> bool
  (cap fs_write) (pre true) (post true) (example (s "hi") => true)
  (append-file "notes/v06_a.txt" s))
(fn r ((p str)) -> str
  (cap fs_read) (pre true) (post true) (example (p "notes/v06_w.txt") => "hi")
  (read-file p))
(fn e ((p str)) -> bool
  (cap fs_read) (pre true) (post true) (example (p "notes/v06_w.txt") => true)
  (file-exists p))
"#;
    let c = prism::compile_source(src).unwrap();
    assert!(c.rust.contains("PRISM_MAX_FILE_BYTES: usize = 1_048_576"));
    assert!(c
        .rust
        .contains("PRISM_MAX_TOTAL_WRITE_BYTES: u64 = 5_242_880"));
    let extra = r#"
#[cfg(test)]
mod v06_limits {
    use super::{prism_append_file, prism_read_file, prism_write_file};
    fn sb() -> std::path::PathBuf {
        std::fs::create_dir_all("sandbox/notes").unwrap();
        std::path::PathBuf::from("sandbox/notes")
    }
    #[test]
    fn single_file_limit_1mb() {
        let _ = sb();
        let big = "a".repeat(1_048_577);
        assert!(!prism_write_file("notes/v06_too_big.txt", &big));
        assert!(!std::path::Path::new("sandbox/notes/v06_too_big.txt").exists());
        let ok = "b".repeat(1_048_576);
        assert!(prism_write_file("notes/v06_exact_1mb.txt", &ok));
        assert_eq!(std::fs::metadata("sandbox/notes/v06_exact_1mb.txt").unwrap().len(), 1_048_576);
        let _ = std::fs::remove_file("sandbox/notes/v06_exact_1mb.txt");
    }
    #[test]
    fn append_file_limit_1mb() {
        let _ = sb();
        let half = "c".repeat(600_000);
        let _ = std::fs::remove_file("sandbox/notes/v06_append.txt");
        assert!(prism_append_file("notes/v06_append.txt", &half));
        assert!(!prism_append_file("notes/v06_append.txt", &half));
        assert_eq!(std::fs::metadata("sandbox/notes/v06_append.txt").unwrap().len(), 600_000);
        let _ = std::fs::remove_file("sandbox/notes/v06_append.txt");
    }
    #[test]
    fn read_file_limit_1mb() {
        let _ = sb();
        let big = "d".repeat(1_048_577);
        std::fs::write("sandbox/notes/v06_big_read.txt", &big).unwrap();
        assert_eq!(prism_read_file("notes/v06_big_read.txt"), "");
        let _ = std::fs::remove_file("sandbox/notes/v06_big_read.txt");
    }
    #[test]
    fn total_write_quota_5mb() {
        let _ = sb();
        let chunk = "e".repeat(1_000_000);
        for i in 0..5 {
            assert!(prism_write_file(&format!("notes/v06_quota_{i}.txt"), &chunk), "write {i}");
        }
        assert!(!prism_write_file("notes/v06_quota_over.txt", &"f".repeat(242_881)));
        assert!(prism_write_file("notes/v06_quota_exact.txt", &"g".repeat(242_880)));
        assert!(!prism_write_file("notes/v06_quota_after.txt", "x"));
        for name in ["notes/v06_quota_0.txt", "notes/v06_quota_1.txt", "notes/v06_quota_2.txt",
                     "notes/v06_quota_3.txt", "notes/v06_quota_4.txt", "notes/v06_quota_exact.txt"] {
            let _ = std::fs::remove_file(format!("sandbox/{}", name));
        }
    }
}
"#;
    let rs = write_tmp("v06_fs_limits.rs", &format!("{}{}", c.rust, extra));
    let exe = tmp_path("v06_fs_limits_tests.exe");
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for test in [
        "v06_limits::single_file_limit_1mb",
        "v06_limits::append_file_limit_1mb",
        "v06_limits::read_file_limit_1mb",
        "v06_limits::total_write_quota_5mb",
    ] {
        let r = run_exact(&exe, test);
        assert!(r.status.success(), "{} failed:\n{}", test, combined(&r));
    }
}

#[test]
fn v06_taint_rejects_read_file_data_in_paths() {
    let cases = [
        r#"(fn f () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file (read-file "notes/out.txt")))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => false) (let ((p str (read-file "notes/out.txt"))) (write-file p "x")))"#,
        r#"(fn leak () -> str (cap fs_read) (pre true) (post true) (example => "x") (read-file "notes/out.txt"))
           (fn f () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file (call leak) "x"))"#,
        r#"(fn writer ((p str)) -> bool (cap fs_write) (pre true) (post true) (example (p "notes/out.txt") => true) (write-file p "x"))
           (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (call writer (read-file "notes/out.txt")))"#,
        r#"(fn f () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists (read-file "notes/out.txt")))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file (read-file "notes/out.txt") "x"))"#,
    ];
    for src in cases {
        let errs = error_codes(src);
        assert!(
            errs.iter().any(|e| e.code == "E_TAINT_PATH"),
            "expected E_TAINT_PATH for:\n{}\ngot {:?}",
            src,
            errs.iter().map(|e| e.code.clone()).collect::<Vec<_>>()
        );
    }
    let allowed = r#"
(fn content ((p str)) -> str
  (cap fs_read) (pre true) (post true) (example (p "notes/out.txt") => "hello")
  (read-file p))
(fn echo () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file "notes/out.txt" (read-file "notes/out.txt")))
(fn writer ((path str)) -> bool
  (cap fs_write) (pre true) (post true) (example (path "notes/out.txt") => true)
  (write-file path "x"))
"#;
    assert!(prism::compile_source(allowed).is_ok());
}
