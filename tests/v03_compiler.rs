//! Integration tests for Prism-IR v0.3 calls and bounded loops (codegen/runtime).

mod common;

use std::fs;
use std::process::Command;

use common::{root, tmp_path, write_tmp};

fn compile_and_run(name: &str, src: &str) -> std::process::Output {
    let c = prism::compile_source(src).expect("source compiles");
    assert!(c.rust.starts_with("#![forbid(unsafe_code)]\n"));
    assert!(!c.rust.contains("unsafe {"));
    assert!(!c.rust.contains("std::process"));
    assert!(!c.rust.contains("std::net"));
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
    Command::new(&exe).output().expect("run generated tests")
}

fn run_named_test(name: &str, src: &str, test: &str, expect_ok: bool) -> String {
    let c = prism::compile_source(src).expect("source compiles");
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
    let run = Command::new(&exe)
        .args(["--exact", test, "--nocapture"])
        .output()
        .expect("run generated test");
    assert_eq!(run.status.success(), expect_ok, "unexpected test status");
    format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    )
}

#[test]
fn v03_valid_fixtures_compile_and_generated_tests_pass() {
    for name in ["call_composition", "loop_accumulators"] {
        let src = fs::read_to_string(
            root()
                .join("fixtures")
                .join("valid")
                .join(format!("{}.prism", name)),
        )
        .unwrap();
        let out = compile_and_run(&format!("it_v03_{}", name), &src);
        assert!(
            out.status.success(),
            "{} tests failed:\n{}\n{}",
            name,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let src = fs::read_to_string(
        root()
            .join("fixtures")
            .join("valid")
            .join("call_composition.prism"),
    )
    .unwrap();
    let c = prism::compile_source(&src).unwrap();
    assert!(c.rust.contains("square(sum_to(n, fuel), fuel)"));
    assert!(c.rust.contains("inc(i, fuel)"));
    assert!(c.rust.contains("checked_sub"));
    assert!(c.rust.contains("\"Loop bound exceeded\""));
    assert!(c.rust.contains("for i in __prism_start_"));
    assert!(!c.rust.contains("std::fs"));
    assert!(!c.rust.contains("unsafe {") && !c.rust.contains("unsafe fn"));
}

#[test]
fn v03_small_programs_execute_and_are_deterministic() {
    let src = r#"
(fn sum5 () -> u32
  (cap none)
  (pre true)
  (post true)
  (example => 10)
  (loop_bounded ((i u32) 0 5) ((acc u32) 0) (max_steps 5) (+ acc i)))

(fn zero () -> u32
  (cap none)
  (pre true)
  (post true)
  (example => 7)
  7)

(fn via_zero () -> u32
  (cap none)
  (pre true)
  (post true)
  (example => 7)
  (call zero))

(fn id64 ((x i64)) -> i64
  (cap none)
  (pre true)
  (post true)
  (example (x 2) => 2)
  x)

(fn lit () -> i64
  (cap none)
  (pre true)
  (post true)
  (example => 2)
  (call id64 2))

(fn sequential ((n u32)) -> u32
  (cap none)
  (pre true)
  (post true)
  (example (n 3) => 6)
  (let ((a u32 (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc i)))
        (b u32 (loop_bounded ((j u32) 0 n) ((acc2 u32) 0) (max_steps 10) (+ acc2 j))))
    (+ a b)))
"#;
    let out = compile_and_run("it_v03_small", src);
    assert!(
        out.status.success(),
        "tests failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let first = prism::compile_source(src).unwrap();
    let second = prism::compile_source(src).unwrap();
    assert_eq!(first.rust, second.rust);
    assert_eq!(first.manifest, second.manifest);
    assert!(first.rust.contains("zero(fuel)"));
    assert!(first.rust.contains("id64(2i64, fuel)"));
}

#[test]
fn v03_loop_bound_runtime_guard_panics_before_iterating() {
    let src = r#"
(fn f () -> u32
  (cap none)
  (pre true)
  (post true)
  (example => 10)
  (loop_bounded ((i u32) 0 10) ((acc u32) 0) (max_steps 5) (+ acc i)))
"#;
    let text = run_named_test("it_v03_bound_guard", src, "tests::test_f_examples", false);
    assert!(text.contains("Loop bound exceeded"), "{}", text);
}

#[test]
fn v03_loop_i64_and_forward_step_call_run() {
    let src = r#"
(fn total ((n u32)) -> u32
  (cap none)
  (pre true)
  (post true)
  (example (n 4) => 10)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 20)
    (+ acc (call inc i))))

(fn inc ((x u32)) -> u32
  (cap none)
  (pre true)
  (post true)
  (example (x 5) => 6)
  (+ x 1))
"#;
    let out = compile_and_run("it_v03_forward", src);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}
