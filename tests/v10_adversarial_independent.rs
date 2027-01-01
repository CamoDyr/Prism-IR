use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::v10::check::check_source;
use prism::v10::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn scratch(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prism_adv_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn prism_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn run_prog(cmd: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(cmd)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {} {:?}: {}", cmd, args, e))
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{} failed (status {:?})\nstdout:\n{}\nstderr:\n{}",
        what,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn codes(profile: Profile, src: &str, libs: Option<&Path>) -> Vec<String> {
    check_source(profile, src, libs)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

fn expect_code(profile: Profile, src: &str, libs: Option<&Path>, code: &str) {
    let got = codes(profile, src, libs);
    assert!(
        got.iter().any(|c| c == code),
        "expected {} for:\n{}\ngot {:?}",
        code,
        src,
        got
    );
}

fn build_cli(
    dir: &Path,
    file: &str,
    profile: &str,
    target: &str,
    lib_dir: Option<&Path>,
    out: &str,
) -> Output {
    let lib = lib_dir.map(|p| p.to_string_lossy().to_string());
    let mut args: Vec<String> = vec![
        "build".into(),
        file.into(),
        "--profile".into(),
        profile.into(),
        "--target".into(),
        target.into(),
        "-o".into(),
        out.into(),
    ];
    if let Some(l) = lib {
        args.push("--lib-dir".into());
        args.push(l);
    }
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_prog(prism_bin().to_str().unwrap(), &refs, dir)
}

fn rustc(args: &[&str], cwd: &Path, label: &str) {
    let out = run_prog("rustc", args, cwd);
    assert_ok(&out, label);
}

#[test]
fn adv_runtime_edges_no_panic_and_exact_int_float_conversion() {
    let dir = scratch("runtime");
    let src = r#"
(fn div_u8 ((a u8) (b u8)) -> u8
  (cap none) (pre true) (post true)
  (example (a 4) (b 2) => 2) (example (a 0) (b 1) => 0) (/ a b))
(fn div_i64 ((a i64) (b i64)) -> i64
  (cap none) (pre true) (post true)
  (example (a 4) (b 2) => 2) (example (a -4) (b 2) => -2) (/ a b))
(fn add_u8 ((a u8) (b u8)) -> u8
  (cap none) (pre true) (post true)
  (example (a 1) (b 2) => 3) (example (a 0) (b 0) => 0) (+ a b))
(fn sub_i64 ((a i64) (b i64)) -> i64
  (cap none) (pre true) (post true)
  (example (a 3) (b 2) => 1) (example (a 0) (b 0) => 0) (- a b))
(fn mul_i64 ((a i64) (b i64)) -> i64
  (cap none) (pre true) (post true)
  (example (a 3) (b 2) => 6) (example (a 0) (b 0) => 0) (* a b))
(fn step_u8 ((acc u8) (x u8)) -> u8
  (cap none) (pre true) (post true)
  (example (acc 1) (x 2) => 3) (example (acc 0) (x 0) => 0) (+ acc x))
(fn double_u8 ((x u8)) -> u8
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 0) => 0) (+ x x))
(fn fold_u8 ((a (arr u8 4))) -> u8
  (cap none) (pre true) (post true)
  (example (a (array-cap 4 1 2 3)) => 6) (example (a (array-cap 4)) => 0)
  (fold step_u8 0 a))
(fn map_u8 ((a (arr u8 4))) -> (arr u8 4)
  (cap none) (pre true) (post true)
  (example (a (array-cap 4 1 2)) => (array-cap 4 2 4))
  (example (a (array-cap 4)) => (array-cap 4))
  (map double_u8 a))
(fn loop_u8 ((n u32)) -> u8
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u8) 0) (max_steps 100000) (+ acc 200)))
(fn big_loop ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) (+ acc 1)))
(fn u8_from_f64 ((x f64)) -> u8
  (cap none) (pre true) (post true)
  (example (x 1.0) => 1) (example (x 0.0) => 0) (to-u8 x))
(fn i32_from_f64 ((x f64)) -> i32
  (cap none) (pre true) (post true)
  (example (x 1.0) => 1) (example (x 0.0) => 0) (to-i32 x))
(fn i64_from_f64 ((x f64)) -> i64
  (cap none) (pre true) (post true)
  (example (x 1.0) => 1) (example (x 0.0) => 0) (to-i64 x))
(fn u64_from_f64 ((x f64)) -> u64
  (cap none) (pre true) (post true)
  (example (x 1.0) => 1) (example (x 0.0) => 0) (to-u64 x))
(fn f64_from_u64 ((x u64)) -> f64
  (cap none) (pre true) (post true)
  (example (x 0) => 0.0) (example (x 1) => 1.0) (to-f64 x))
(fn f64_from_i64 ((x i64)) -> f64
  (cap none) (pre true) (post true)
  (example (x 0) => 0.0) (example (x 1) => 1.0) (to-f64 x))
"#;
    fs::write(dir.join("rt.prism"), src).unwrap();
    let b = build_cli(&dir, "rt.prism", "sw-gb", "rust-nostd", None, "rt.rs");
    assert_ok(&b, "build runtime edges");
    let code = fs::read_to_string(dir.join("rt.rs")).unwrap();
    for bad in [
        "panic!", ".unwrap(", ".expect(", "unsafe {", " as u", " as i", "f64 as",
    ] {
        assert!(
            !code.contains(bad),
            "forbidden token {bad:?} in no_std output"
        );
    }
    rustc(
        &[
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--crate-name",
            "advrt",
            "-D",
            "warnings",
            "rt.rs",
            "-o",
            "libadvrt.rlib",
        ],
        &dir,
        "rustc no_std runtime lib",
    );
    let harness = r#"
extern crate advrt;
use advrt::*;

#[test]
fn runtime_edges() {
    assert_eq!(div_u8(1, 0), Err(PrismError::DivisionByZero));
    assert_eq!(div_u8(0, 0), Err(PrismError::DivisionByZero));
    assert_eq!(div_i64(i64::MIN, -1), Err(PrismError::Overflow));
    assert_eq!(div_i64(i64::MIN, 1), Ok(i64::MIN));
    assert_eq!(div_i64(i64::MIN, 2), Ok(i64::MIN / 2));
    assert_eq!(div_i64(-7, 2), Ok(-3));
    assert_eq!(add_u8(255, 1), Err(PrismError::Overflow));
    assert_eq!(add_u8(0, 0), Ok(0));
    assert_eq!(sub_i64(i64::MIN, 1), Err(PrismError::Overflow));
    assert_eq!(sub_i64(i64::MAX, -1), Err(PrismError::Overflow));
    assert_eq!(mul_i64(i64::MIN, -1), Err(PrismError::Overflow));
    assert_eq!(mul_i64(0, i64::MIN), Ok(0));
    assert_eq!(fold_u8(PrismArr::new(&[255u8, 1, 0, 0])), Err(PrismError::Overflow));
    assert_eq!(fold_u8(PrismArr::new(&[1u8, 2, 3, 0])), Ok(6));
    assert_eq!(map_u8(PrismArr::new(&[200u8, 1, 0, 0])), Err(PrismError::Overflow));
    assert_eq!(loop_u8(2), Err(PrismError::Overflow));
    assert_eq!(loop_u8(1), Ok(200));
    assert_eq!(loop_u8(0), Ok(0));
    assert_eq!(big_loop(u32::MAX), Err(PrismError::LoopBound));

    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 256.0, -256.0] {
        assert_eq!(u8_from_f64(x), Err(PrismError::Overflow), "u8 {}", x);
    }
    assert_eq!(u8_from_f64(-0.9), Ok(0));
    assert_eq!(u8_from_f64(-0.0), Ok(0));
    assert_eq!(u8_from_f64(0.999), Ok(0));
    assert_eq!(u8_from_f64(255.999), Ok(255));
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2147483648.0, -2147483650.0] {
        assert_eq!(i32_from_f64(x), Err(PrismError::Overflow), "i32 {}", x);
    }
    assert_eq!(i32_from_f64(2147483647.9), Ok(2147483647));
    assert_eq!(i32_from_f64(-2147483648.9), Ok(-2147483648));
    assert_eq!(i64_from_f64(-9223372036854775808.0), Ok(i64::MIN));
    assert_eq!(i64_from_f64(9223372036854775808.0), Err(PrismError::Overflow));
    assert_eq!(i64_from_f64(-9223372036854777856.0), Err(PrismError::Overflow));
    assert_eq!(i64_from_f64(-0.9), Ok(0));
    assert_eq!(u64_from_f64(18446744073709549568.0), Ok(18446744073709549568));
    assert_eq!(u64_from_f64(18446744073709551616.0), Err(PrismError::Overflow));
    assert_eq!(u64_from_f64(f64::NAN), Err(PrismError::Overflow));
    assert_eq!(u64_from_f64(-1.0), Err(PrismError::Overflow));

    let mut us: Vec<u64> = vec![
        0, 1, 2, 3, (1u64 << 53) - 1, 1u64 << 53, (1 << 53) + 1, (1 << 53) + 3,
        (1 << 54) - 1, 1 << 54, u64::MAX, 14037279428536751483, 18446744073709549568,
    ];
    let mut state: u64 = 0x1234_5678_9abc_def0;
    for _ in 0..5000 {
        us.push(state);
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    }
    for v in us {
        assert_eq!(f64_from_u64(v), Ok(v as f64), "u64->f64 {}", v);
    }
    let mut is: Vec<i64> = vec![
        i64::MIN, i64::MIN + 1, i64::MAX, i64::MAX - 1, 0, -1, 1,
        3440020011162704335, -3440020011162704335, (1i64 << 53) + 1, -(1i64 << 53) - 1,
    ];
    let mut state_i: i64 = 0x1234_5678_9abc_def0u64 as i64;
    for _ in 0..5000 {
        is.push(state_i);
        state_i = state_i.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    }
    for v in is {
        assert_eq!(f64_from_i64(v), Ok(v as f64), "i64->f64 {}", v);
    }
}
"#;
    fs::write(dir.join("harness.rs"), harness).unwrap();
    rustc(
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "harness.rs",
            "--extern",
            "advrt=libadvrt.rlib",
            "-L",
            ".",
            "-o",
            "harness.exe",
        ],
        &dir,
        "rustc runtime harness",
    );
    let rr = run_prog(dir.join("harness.exe").to_str().unwrap(), &[], &dir);
    assert_ok(&rr, "run runtime harness");
    assert!(String::from_utf8_lossy(&rr.stdout).contains("test result: ok."));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn adv_taint_container_and_interprocedural_laundering_is_blocked() {
    let chain = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((b (bytes 2) (if (== (read-file "notes/in.txt") "go") b"AB" b"CD"))
        (a (arr u32 2) (array-cap 2 1 2)))
    (let ((a2 (arr u32 2) (set-or a (bytes-len b) 7))
          (v u32 (get-or a2 0 0)))
      (if (== v 7)
        (let ((w bool (write-file "reports/out.txt" "x"))) true)
        true))))
"#;
    expect_code(Profile::V10, chain, None, "E_TAINT_IMPLICIT");

    let filtered = r#"
(fn idb ((x bool)) -> bool
  (cap none) (pre true) (post true)
  (example (x true) => true) (example (x false) => false) x)
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((b bool (== (read-file "notes/in.txt") "go"))
        (a (arr bool 2) (array-cap 2 b false)))
    (if (== (len (filter idb a)) 2)
      (let ((w bool (write-file "reports/out.txt" "x"))) true)
      true)))
"#;
    expect_code(Profile::V10, filtered, None, "E_TAINT_IMPLICIT");

    let returned_container = r#"
(fn mk () -> (arr bool 2)
  (cap fs_read) (pre true) (post true)
  (example => (array-cap 2 true false))
  (example => (array-cap 2 false false))
  (array-cap 2 (== (read-file "notes/in.txt") "go") false))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (if (get-or (call mk) 0 false)
    (let ((w bool (write-file "reports/out.txt" "x"))) true)
    true))
"#;
    expect_code(Profile::V10, returned_container, None, "E_TAINT_IMPLICIT");

    let leak_path = r#"
(fn leak () -> str
  (cap fs_read) (pre true) (post true)
  (example => "a") (example => "b")
  (read-file "notes/in.txt"))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((w bool (write-file (call leak) "x"))) true))
"#;
    expect_code(Profile::V10, leak_path, None, "E_TAINT_PATH");

    let probe_cond = r#"
(fn probe () -> bool
  (cap fs_read) (pre true) (post true)
  (example => true) (example => false)
  (== (read-file "notes/in.txt") "go"))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (if (call probe)
    (let ((w bool (write-file "reports/out.txt" "x"))) true)
    true))
"#;
    expect_code(Profile::V10, probe_cond, None, "E_TAINT_IMPLICIT");

    let param_path = r#"
(fn w2 ((p str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "reports/a.txt") => true) (example (p "reports/b.txt") => true)
  (write-file p "x"))
(fn w1 ((p str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "reports/a.txt") => true) (example (p "reports/b.txt") => true)
  (call w2 p))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (call w1 (read-file "notes/in.txt")))
"#;
    expect_code(Profile::V10, param_path, None, "E_TAINT_PATH");

    let param_cond = r#"
(fn wb ((flag bool)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) => true) (example (flag false) => false)
  (if flag
    (let ((w bool (write-file "reports/out.txt" "x"))) true)
    false))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (call wb (== (read-file "notes/in.txt") "go")))
"#;
    expect_code(Profile::V10, param_cond, None, "E_TAINT_IMPLICIT");

    let call_in_tainted_branch = r#"
(fn emit () -> bool
  (cap fs_write) (pre true) (post true)
  (example => true) (example => true)
  (write-file "reports/out.txt" "x"))
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (if (== (read-file "notes/in.txt") "go")
    (call emit)
    true))
"#;
    expect_code(
        Profile::V10,
        call_in_tainted_branch,
        None,
        "E_TAINT_IMPLICIT",
    );

    let loop_branch = r#"
(fn emit ((n u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (n 1) => true) (example (n 2) => true)
  (write-file "reports/out.txt" "x"))
(fn attack ((mode u32)) -> u32
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => 1) (example (mode 2) => 2)
  (loop_bounded ((i u32) 0 (if (== (read-file "notes/in.txt") "go") 2 0))
                ((acc u32) 0) (max_steps 10)
    (+ acc (if (call emit i) 1 0))))
"#;
    expect_code(Profile::V10, loop_branch, None, "E_TAINT_IMPLICIT");

    let clean = r#"
(fn wclean ((p str) (c str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "reports/a.txt") (c "x") => true)
  (example (p "reports/b.txt") (c "y") => true)
  (write-file p c))
(fn ok ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (if (== mode 1)
    (let ((w bool (write-file "reports/out.txt" (read-file "notes/in.txt"))))
      (let ((w2 bool (call wclean "reports/a.txt" (read-file "notes/in.txt")))) true))
    true))
"#;
    let got = codes(Profile::V10, clean, None);
    assert!(
        got.is_empty(),
        "clean content-only taint unexpectedly rejected: {:?}",
        got
    );
}

#[test]
fn adv_stack_budget_blocks_imports_callbacks_and_padding() {
    let dir = scratch("stack");
    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();
    fs::write(
        libs.join("liba.prism"),
        r#"(lib liba (export f))
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 30000) b"OK")) x))
"#,
    )
    .unwrap();
    fs::write(
        libs.join("libb.prism"),
        r#"(lib libb (export g))
(use "liba" (f))
(fn g ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 30000) b"OK")) (call f x)))
"#,
    )
    .unwrap();
    let chain = r#"
(use "libb" (g as run))
(fn entry ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 10000) b"OK")) (call run x)))
"#;
    expect_code(Profile::SwGb, chain, Some(&libs), "E_STACK_BUDGET");

    let callback = r#"
(fn cb ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 4)
  (let ((buf (bytes 20000) b"OK")) (+ x x)))
(fn caller ((a (arr u32 4))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 4 1)) => 2)
  (example (a (array-cap 4)) => 0)
  (let ((buf (bytes 20000) b"OK")) (get-or (map cb a) 0 0)))
"#;
    expect_code(Profile::SwGb, callback, None, "E_STACK_BUDGET");

    let mut padding = String::from(
        "(fn padded ((x u32)) -> u32\n  (cap none) (pre true) (post true)\n  (example (x 1) => 1) (example (x 2) => 2)\n  (let (",
    );
    for i in 0..8 {
        padding.push_str(&format!("(b{} (bytes 4091) b\"\")", i));
    }
    padding.push_str(") x))\n");
    expect_code(Profile::SwGb, &padding, None, "E_STACK_BUDGET");

    let small = r#"
(fn small ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 16) b"OK")) x))
"#;
    let got = codes(Profile::SwGb, small, None);
    assert!(
        !got.iter().any(|c| c == "E_STACK_BUDGET"),
        "small frame rejected: {:?}",
        got
    );
    let nested = r#"
(fn nested ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10)
    (loop_bounded ((j u32) 0 n) ((inner u32) 0) (max_steps 10) (+ inner j))))
"#;
    expect_code(Profile::SwGb, nested, None, "E_LOOP_BOUND");
    let loop_ret = r#"
(fn loop_ret ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (ret 1)))
"#;
    expect_code(Profile::SwGb, loop_ret, None, "E_LOOP_BODY");
    let loop_call = r#"
(fn has_loop ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc 1)))
(fn caller ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 1) => 1) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc (call has_loop i))))
"#;
    expect_code(Profile::SwGb, loop_call, None, "E_LOOP_BOUND");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn adv_rust_codegen_hostile_names_literals_and_v10_bytes() {
    let dir = scratch("codegen");
    let names = r#"
(fn foo ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (+ x 1))
(fn foo_with_fuel ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 10) (example (x 2) => 20)
  (* x 10))
(fn match ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (call foo x))
(fn prism_charge ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 10) (example (x 2) => 20)
  (call foo_with_fuel x))
(fn add-acc ((a-b u32) (x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (a-b 1) (x 2) => 3) (example (a-b 4) (x 5) => 6)
  (let ((bad-name u32 7)) (+ x 1)))
(fn neg-zero ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 0) (example (x 2) => 0)
  -0)
(fn silent ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 1) => true) (example (x 0) => true)
  true)
"#;
    fs::write(dir.join("names.prism"), names).unwrap();
    let b = build_cli(&dir, "names.prism", "sw-gb", "rust-nostd", None, "names.rs");
    assert_ok(&b, "build hostile names");
    rustc(
        &[
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "-D",
            "warnings",
            "names.rs",
            "-o",
            "libnames.rlib",
        ],
        &dir,
        "rustc hostile names lib",
    );
    rustc(
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "names.rs",
            "-o",
            "names_tests.exe",
        ],
        &dir,
        "rustc hostile names tests",
    );
    let nr = run_prog(dir.join("names_tests.exe").to_str().unwrap(), &[], &dir);
    assert_ok(&nr, "run hostile names tests");
    assert!(String::from_utf8_lossy(&nr.stdout).contains("test result: ok."));
    let pb = build_cli(&dir, "names.prism", "v10", "python", None, "names.py");
    assert_ok(&pb, "build hostile names python");
    let py = if cfg!(windows) { "py" } else { "python3" };
    let mut py_args: Vec<&str> = Vec::new();
    if cfg!(windows) {
        py_args.push("-3.12");
    }
    py_args.push("names.py");
    let pr = run_prog(py, &py_args, &dir);
    assert_ok(&pr, "run hostile names python");
    assert!(String::from_utf8_lossy(&pr.stderr).contains("OK"));

    let libs = dir.join("libs");
    fs::create_dir_all(&libs).unwrap();
    fs::write(
        libs.join("my-lib.prism"),
        r#"(lib my-lib (export my-fn))
(fn my-fn ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (+ x 1))
"#,
    )
    .unwrap();
    fs::write(
        dir.join("uses_dash.prism"),
        r#"(use "my-lib" (my-fn))
(fn g ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (call my-fn x))
"#,
    )
    .unwrap();
    let bl = build_cli(
        &dir,
        "uses_dash.prism",
        "sw-gb",
        "rust-nostd",
        Some(&libs),
        "uses_dash.rs",
    );
    assert_ok(&bl, "build dashed library");
    rustc(
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "uses_dash.rs",
            "-o",
            "uses_dash.exe",
        ],
        &dir,
        "rustc dashed library test",
    );
    let dr = run_prog(dir.join("uses_dash.exe").to_str().unwrap(), &[], &dir);
    assert_ok(&dr, "run dashed library test");

    let huge = format!(
        "(fn f ((x u32)) -> f64 (cap none) (pre true) (post true) (example (x 1) => 0.0) (example (x 2) => 0.0) {}.0)",
        "9".repeat(400)
    );
    expect_code(Profile::SwGb, &huge, None, "E_LITERAL");
    expect_code(Profile::V10, &huge, None, "E_LITERAL");

    let v10_bytes = r#"
(fn bmix ((b (bytes 8))) -> u32
  (cap none) (pre true) (post true)
  (example (b b"AB") => 72) (example (b b"") => 5)
  (let ((c bytes b"hi") (d bytes b"xyz"))
    (+ (+ (bytes-len b) (bytes-len c))
       (+ (bytes-len d) (to-u32 (byte-at-or b 0 0))))))
"#;
    fs::write(dir.join("bytes10.prism"), v10_bytes).unwrap();
    let vb = build_cli(&dir, "bytes10.prism", "v10", "rust", None, "bytes10.rs");
    assert_ok(&vb, "build v10 bare bytes");
    let v10_code = fs::read_to_string(dir.join("bytes10.rs")).unwrap();
    assert!(
        v10_code.contains("Cow<'static, [u8]>"),
        "v10 bytes must use Cow representation"
    );
    rustc(
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "bytes10.rs",
            "-o",
            "bytes10_tests.exe",
        ],
        &dir,
        "rustc v10 bytes tests",
    );
    let vbr = run_prog(dir.join("bytes10_tests.exe").to_str().unwrap(), &[], &dir);
    assert_ok(&vbr, "run v10 bytes tests");
    assert!(String::from_utf8_lossy(&vbr.stdout).contains("test result: ok."));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn adv_visual_stdlib_is_synced_and_sw_gb_import_safe() {
    let stdlib = repo().join("stdlib");
    let good = r#"
(use "visual" (progress_pct) (bar_fill) (bar_level))
(fn adv_vis ((done u32) (total u32)) -> u32
  (cap none) (pre (> total 0)) (post (<= result 100))
  (example (done 50) (total 100) => 50)
  (example (done 0) (total 10) => 0)
  (call progress_pct done total))
"#;
    let got = codes(Profile::SwGb, good, Some(&stdlib));
    assert!(got.is_empty(), "visual sw-gb import failed: {:?}", got);

    let dir = scratch("visual");
    fs::write(dir.join("vis.prism"), good).unwrap();
    let b = build_cli(
        &dir,
        "vis.prism",
        "sw-gb",
        "rust-nostd",
        Some(&stdlib),
        "vis.rs",
    );
    assert_ok(&b, "build visual sw-gb");
    rustc(
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "vis.rs",
            "-o",
            "vis_tests.exe",
        ],
        &dir,
        "rustc visual sw-gb test",
    );
    let rr = run_prog(dir.join("vis_tests.exe").to_str().unwrap(), &[], &dir);
    assert_ok(&rr, "run visual sw-gb tests");
    assert!(String::from_utf8_lossy(&rr.stdout).contains("test result: ok."));

    let bad = r#"
(use "visual" (status_label))
(fn adv_bad ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
"#;
    expect_code(Profile::SwGb, bad, Some(&stdlib), "E_SW_GB_TYPE");

    let full_v10 = r#"
(use "visual" (report_write))
(fn adv_rep ((done u32) (total u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (done 0) (total 10) => true)
  (example (done 10) (total 10) => true)
  (call report_write done total "reports/adv_visual.txt"))
"#;
    let v10_codes = codes(Profile::V10, full_v10, Some(&stdlib));
    assert!(
        v10_codes.is_empty(),
        "full visual API missing in repo stdlib: {:?}",
        v10_codes
    );
    let _ = fs::remove_dir_all(&dir);
}
