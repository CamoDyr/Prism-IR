use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("prism_v10_cg_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn prism(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run prism")
}

fn run_open(args: &[&str], cwd: &Path) -> Output {
    Command::new(args[0])
        .args(&args[1..])
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run command {:?} failed: {}", args, e))
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{} failed: status={:?}\nstdout={}\nstderr={}",
        label,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn build(dir: &Path, src: &str, profile: &str, target: &str, out_file: &str) {
    fs::write(dir.join("m.prism"), src).unwrap();
    let out = prism(
        &[
            "build",
            "m.prism",
            "--profile",
            profile,
            "--target",
            target,
            "-o",
            out_file,
        ],
        dir,
    );
    assert_ok(&out, &format!("prism build {} {}", profile, target));
}

#[test]
fn sw_gb_rust_nostd_codegen_lib_test_and_edges() {
    let dir = temp_dir("swgb");
    let src = r#"
(fn cast_u8 ((x f64)) -> u8
  (cap none) (pre true) (post true)
  (example (x 0.0) => 0) (example (x 255.9) => 255)
  (to-u8 x))
(fn pre_fail ((x u32)) -> u32
  (cap none) (pre (> x 0)) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn post_fail ((x u32)) -> u32
  (cap none) (pre (<= x 100)) (post (<= result 10))
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn fuel_fn ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 2) => 0) (example (n 3) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) acc))
(fn is_even ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 2) => true) (example (x 3) => false) (== (* (/ x 2) 2) x))
(fn double ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 0) => 0) (example (x 21) => 42) (* x 2))
(fn add_acc ((acc u32) (x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (acc 0) (x 5) => 5) (example (acc 7) (x 8) => 15) (+ acc x))
(fn arr_ops ((a (arr u32 8))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 8 1 2 3 4)) => 12) (example (a (array-cap 8)) => 0)
  (fold add_acc 0 (map double (filter is_even a))))
(fn b_ops ((b (bytes 8))) -> u32
  (cap none) (pre true) (post true)
  (example (b b"AB") => 67) (example (b b"") => 0)
  (+ (bytes-len b) (to-u32 (byte-at-or b 0 0))))
"#;
    build(&dir, src, "sw-gb", "rust-nostd", "out.rs");
    let code = fs::read_to_string(dir.join("out.rs")).unwrap();
    assert!(
        code.starts_with("#![no_std]\n#![forbid(unsafe_code)]\n"),
        "{code:.300}"
    );
    for bad in [
        "extern crate alloc",
        "Vec<",
        "String",
        "Box",
        "Cow<'",
        "panic!",
        ".unwrap(",
        ".expect(",
        " as u",
        " as i",
        "f64 as",
    ] {
        assert!(
            !code.contains(bad),
            "forbidden construct {bad:?} in sw-gb output"
        );
    }
    let lib = run_open(
        &[
            "rustc",
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--crate-name",
            "generated",
            "-D",
            "warnings",
            "out.rs",
            "-o",
            "libgenerated.rlib",
        ],
        &dir,
    );
    assert_ok(&lib, "rustc --crate-type lib -D warnings");
    let built = run_open(
        &[
            "rustc",
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "out.rs",
            "-o",
            "tests.exe",
        ],
        &dir,
    );
    assert_ok(&built, "rustc --test -D warnings");
    let exe = dir.join("tests.exe");
    let tests = run_open(&[exe.to_str().unwrap()], &dir);
    assert_ok(&tests, "generated sw-gb tests");
    let stdout = String::from_utf8_lossy(&tests.stdout);
    assert!(stdout.contains("test result: ok."), "{stdout}");

    let harness = r#"
extern crate generated;
use generated::*;
#[test]
fn edge_cases() {
    assert_eq!(cast_u8(f64::NAN), Err(PrismError::Overflow));
    assert_eq!(cast_u8(-0.9), Ok(0));
    assert_eq!(cast_u8(255.9), Ok(255));
    assert_eq!(cast_u8(256.0), Err(PrismError::Overflow));
    assert_eq!(cast_u8(-1.0), Err(PrismError::Overflow));
    assert_eq!(cast_u8(f64::INFINITY), Err(PrismError::Overflow));
    assert_eq!(pre_fail(0), Err(PrismError::Precondition));
    assert_eq!(post_fail(11), Err(PrismError::Postcondition));
    assert_eq!(fuel_fn(100000), Ok(0));
    assert_eq!(fuel_fn(100001), Err(PrismError::LoopBound));
}
"#;
    fs::write(dir.join("harness.rs"), harness).unwrap();
    let h = run_open(
        &[
            "rustc",
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "harness.rs",
            "--extern",
            "generated=libgenerated.rlib",
            "-L",
            ".",
            "-o",
            "harness.exe",
        ],
        &dir,
    );
    assert_ok(&h, "rustc edge harness");
    let hexe = dir.join("harness.exe");
    let hr = run_open(&[hexe.to_str().unwrap()], &dir);
    assert_ok(&hr, "edge harness run");
    let hout = String::from_utf8_lossy(&hr.stdout);
    assert!(hout.contains("test result: ok."), "{hout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v10_rust_and_python_codegen_collectively_compile_and_run() {
    let src = r#"
(fn is_even ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 2) => true) (example (x 3) => false) (== (* (/ x 2) 2) x))
(fn double ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 0) => 0) (example (x 21) => 42) (* x 2))
(fn add_acc ((acc u32) (x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (acc 0) (x 5) => 5) (example (acc 7) (x 8) => 15) (+ acc x))
(fn arr_ops ((a (arr u32 4))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 4 1 2 3 4)) => 12) (example (a (array-cap 4)) => 0)
  (fold add_acc 0 (map double (filter is_even a))))
(fn b_ops ((b (bytes 8))) -> u32
  (cap none) (pre true) (post true)
  (example (b b"AB") => 67) (example (b b"") => 0)
  (+ (bytes-len b) (to-u32 (byte-at-or b 0 0))))
(fn cast_f64 ((x f64)) -> u8
  (cap none) (pre true) (post true)
  (example (x 0.0) => 0) (example (x 1.9) => 1)
  (to-u8 x))
"#;
    let rust_dir = temp_dir("v10rs");
    build(&rust_dir, src, "v10", "rust", "out.rs");
    let rc = run_open(
        &[
            "rustc",
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "out.rs",
            "-o",
            "tests.exe",
        ],
        &rust_dir,
    );
    assert_ok(&rc, "v10 rust rustc --test");
    let rexe = rust_dir.join("tests.exe");
    let rr = run_open(&[rexe.to_str().unwrap()], &rust_dir);
    assert_ok(&rr, "v10 rust tests run");
    assert!(String::from_utf8_lossy(&rr.stdout).contains("test result: ok."));
    let _ = fs::remove_dir_all(&rust_dir);

    let py_dir = temp_dir("v10py");
    build(&py_dir, src, "v10", "python", "out.py");
    let py = if cfg!(windows) {
        run_open(&["py", "-3.12", "out.py"], &py_dir)
    } else {
        run_open(&["python3", "out.py"], &py_dir)
    };
    assert_ok(&py, "v10 python unittest run");
    let pout = String::from_utf8_lossy(&py.stderr);
    assert!(pout.contains("OK"), "{pout}");
    let _ = fs::remove_dir_all(&py_dir);
}

#[test]
fn v10_and_sw_gb_imported_callbacks_and_transitive_libs() {
    let dir = temp_dir("lelcg");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();
    fs::write(
        libs.join("base.prism"),
        r#"(lib base (export inc))
(fn inc ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (+ x 1))
"#,
    )
    .unwrap();
    fs::write(
        libs.join("calc.prism"),
        r#"(lib calc (export twice is_even addp))
(use "base" (inc))
(fn twice ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 4)
  (+ (call inc x) (- x 1)))
(fn is_even ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 2) => true) (example (x 3) => false)
  (== (* (/ x 2) 2) x))
(fn addp ((acc u32) (x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (acc 0) (x 5) => 5) (example (acc 7) (x 8) => 15)
  (+ acc x))
"#,
    )
    .unwrap();
    // twice(x) = (x+1)+(x-1) = 2x; for even [2,4] => [4,8] => sum 12.
    let src = r#"
(use "calc" (twice as dbl) (is_even) (addp))
(fn use_arr ((a (arr u32 8))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 8 1 2 3 4)) => 12) (example (a (array-cap 8)) => 0)
  (fold addp 0 (map dbl (filter is_even a))))
"#;
    for (profile, target, out_file) in [
        ("sw-gb", "rust-nostd", "out.rs"),
        ("v10", "rust", "out.rs"),
        ("v10", "python", "out.py"),
    ] {
        let d = dir.join(format!("{}_{}", profile, target));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("m.prism"), src).unwrap();
        let lib_arg = libs.to_str().unwrap();
        let out = prism(
            &[
                "build",
                "m.prism",
                "--profile",
                profile,
                "--target",
                target,
                "--lib-dir",
                lib_arg,
                "-o",
                out_file,
            ],
            &d,
        );
        assert_ok(&out, &format!("LEL build {} {}", profile, target));
        if target == "python" {
            let py = if cfg!(windows) {
                run_open(&["py", "-3.12", out_file], &d)
            } else {
                run_open(&["python3", out_file], &d)
            };
            assert_ok(&py, "LEL python tests");
            assert!(String::from_utf8_lossy(&py.stderr).contains("OK"));
        } else {
            if profile == "sw-gb" {
                let code = fs::read_to_string(d.join(out_file)).unwrap();
                assert!(
                    code.contains("calc__twice_with_fuel"),
                    "prefixed lib function missing"
                );
                assert!(
                    code.contains("base__inc_with_fuel"),
                    "transitive lib function missing"
                );
            }
            let tc = run_open(
                &[
                    "rustc",
                    "--edition",
                    "2021",
                    "--test",
                    "-D",
                    "warnings",
                    out_file,
                    "-o",
                    "tests.exe",
                ],
                &d,
            );
            assert_ok(&tc, &format!("LEL rustc test {}", profile));
            let exe = d.join("tests.exe");
            let rr = run_open(&[exe.to_str().unwrap()], &d);
            assert_ok(&rr, "LEL rust tests run");
            assert!(String::from_utf8_lossy(&rr.stdout).contains("test result: ok."));
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
