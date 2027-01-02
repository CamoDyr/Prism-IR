use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::mcp_json::{self, Json};
use prism::v10::check::check_source;
use prism::v10::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn scratch(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prism_r11_{}_{}_{}", tag, std::process::id(), n));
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

fn run(cmd: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(cmd)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {} {:?}: {}", cmd, args, e))
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{} failed\nstdout:\n{}\nstderr:\n{}",
        what,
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

fn build(dir: &Path, name: &str, src: &str, profile: &str, target: &str) -> PathBuf {
    let src_path = dir.join(format!("{}.prism", name));
    fs::write(&src_path, src).unwrap();
    let out_ext = if target == "python" { "py" } else { "rs" };
    let out_path = dir.join(format!("{}.{}", name, out_ext));
    let out = run(
        prism_bin().to_str().unwrap(),
        &[
            "build",
            src_path.to_str().unwrap(),
            "--profile",
            profile,
            "--target",
            target,
            "-o",
            out_path.to_str().unwrap(),
            "--force",
        ],
        dir,
    );
    assert_ok(&out, &format!("build {} {}", profile, target));
    out_path
}

fn py_cmd() -> (String, Vec<String>) {
    for (exe, pre) in [
        ("py", vec!["-3.12"]),
        ("python3", vec![]),
        ("python", vec![]),
    ] {
        if Command::new(exe)
            .args(pre.iter().copied().chain(["--version"]))
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return (exe.to_string(), pre.into_iter().map(String::from).collect());
        }
    }
    panic!("no Python 3 interpreter found");
}

fn run_py(path: &Path, cwd: &Path) -> Output {
    let (exe, mut args) = py_cmd();
    args.push(path.to_string_lossy().into_owned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(&exe, &refs, cwd)
}

#[test]
fn r11_taint_early_ret_and_short_circuit() {
    let early = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((x u32 (if (== (read-file "notes/in.txt") "go") (ret true) 0)))
    (write-file "reports/out.txt" "x")))
"#;
    expect_code(Profile::V10, early, None, "E_TAINT_IMPLICIT");

    let early_append = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((x u32 (if (== (read-file "notes/in.txt") "go") (ret true) 0)))
    (append-file "reports/out.txt" "x")))
"#;
    expect_code(Profile::V10, early_append, None, "E_TAINT_IMPLICIT");

    let callee = r#"
(fn sink ((flag bool)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) => true) (example (flag false) => true)
  (let ((z u32 (if flag (ret true) 0)))
    (write-file "reports/out.txt" "x")))
(fn attack ((m u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (m 1) => true) (example (m 2) => true)
  (call sink (== (read-file "notes/in.txt") "go")))
"#;
    expect_code(Profile::V10, callee, None, "E_TAINT_IMPLICIT");

    let retval = r#"
(fn gate ((p str)) -> bool
  (cap fs_read) (pre true) (post true)
  (example (p "notes/a.txt") => true) (example (p "notes/b.txt") => false)
  (let ((z u32 (if (== (read-file p) "go") (ret true) 0)))
    false))
(fn attack ((m u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (m 1) => true) (example (m 2) => true)
  (if (call gate "notes/in.txt")
    (write-file "reports/out.txt" "x")
    true))
"#;
    expect_code(Profile::V10, retval, None, "E_TAINT_IMPLICIT");

    let or_short = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (or (== (read-file "notes/in.txt") "go")
      (write-file "reports/out.txt" "x")))
"#;
    expect_code(Profile::V10, or_short, None, "E_TAINT_IMPLICIT");

    let and_short = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (and (== (read-file "notes/in.txt") "go")
       (write-file "reports/out.txt" "x")))
"#;
    expect_code(Profile::V10, and_short, None, "E_TAINT_IMPLICIT");

    let short_callee = r#"
(fn sink ((flag bool)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) => true) (example (flag false) => true)
  (write-file "reports/out.txt" "x"))
(fn attack ((m u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (m 1) => true) (example (m 2) => true)
  (or (== (read-file "notes/in.txt") "go") (call sink true)))
"#;
    expect_code(Profile::V10, short_callee, None, "E_TAINT_IMPLICIT");

    let safe = r#"
(fn attack ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((x u32 (if (> mode 1) (ret true) 0)))
    (write-file "reports/out.txt" "x")))
"#;
    let got = codes(Profile::V10, safe, None);
    assert!(
        !got.iter().any(|c| c == "E_TAINT_IMPLICIT"),
        "untainted early return falsely flagged: {:?}",
        got
    );
}

#[test]
fn r11_r14_examples_loop_bindings_reserved_and_lel_exports() {
    let ex_io = r#"
(fn f ((n u32)) -> u32
  (cap fs_write) (pre true) (post true)
  (example (n (loop_bounded ((i u32) 0 2) ((a u32) 0) (max_steps 5)
                (let ((w bool (write-file "reports/out.txt" "x"))) a))) => 0)
  (example (n 0) => 0)
  n)
"#;
    expect_code(Profile::V10, ex_io, None, "E_CAP_DENIED");

    let ex_nest = r#"
(fn f ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n (loop_bounded ((i u32) 0 2) ((a u32) 0) (max_steps 5)
                (loop_bounded ((j u32) 0 1) ((b u32) 0) (max_steps 2) (+ a b)))) => 0)
  (example (n 0) => 0)
  n)
"#;
    expect_code(Profile::V10, ex_nest, None, "E_LOOP_BOUND");
    expect_code(Profile::SwGb, ex_nest, None, "E_LOOP_BOUND");

    let ex_ret = r#"
(fn f ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n (loop_bounded ((i u32) 0 2) ((a u32) 0) (max_steps 5) (ret 7))) => 0)
  (example (n 0) => 0)
  n)
"#;
    expect_code(Profile::V10, ex_ret, None, "E_LOOP_BODY");

    let ex_call = r#"
(fn h ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 0) => 0) (example (n 1) => 1)
  (loop_bounded ((i u32) 0 n) ((a u32) 0) (max_steps 5) (+ a 1)))
(fn f ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n (loop_bounded ((i u32) 0 2) ((a u32) 0) (max_steps 5) (call h i))) => 0)
  (example (n 0) => 0)
  n)
"#;
    expect_code(Profile::V10, ex_call, None, "E_LOOP_BOUND");

    let dup_index = r#"
(fn f ((i u32)) -> u32
  (cap none) (pre true) (post true)
  (example (i 5) => 5)
  (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 5) (+ acc i)))
"#;
    let dup_acc = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 5) => 5)
  (loop_bounded ((a u32) 0 2) ((a u32) 0) (max_steps 5) (+ a x)))
"#;
    for profile in [Profile::V10, Profile::SwGb] {
        expect_code(profile, dup_index, None, "E_DUPLICATE_BINDING");
        expect_code(profile, dup_acc, None, "E_DUPLICATE_BINDING");
    }

    for name in ["if", "unsafe", "_", "result", "__prism_x"] {
        let src = format!(
            "(fn {} ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)",
            name
        );
        expect_code(Profile::V10, &src, None, "E_RESERVED_IDENT");
    }
    let reserved_binding = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1)
  (let ((result u32 x)) result))
"#;
    expect_code(Profile::V10, reserved_binding, None, "E_RESERVED_IDENT");

    let libs = scratch("ghost");
    fs::write(
        libs.join("ghost.prism"),
        r#"(lib ghost (export f))
(fn other ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
"#,
    )
    .unwrap();
    let main = r#"
(use "ghost" (f))
(fn ghost__f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 100) (example (x 2) => 101) (+ x 99))
(fn main ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 100) (example (x 2) => 101) (call f x))
"#;
    expect_code(Profile::V10, main, Some(&libs), "E_IMPORT");
    let _ = fs::remove_dir_all(&libs);
}

#[test]
fn r11_rust_zero_args_loop_guard_and_fuel_boundary() {
    let dir = scratch("rust");
    let src = r#"
(fn z () -> u32
  (cap none) (pre true) (post true)
  (example => 5)
  5)
(fn fuel ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 2) => 0)
  (example (n 99999) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) acc))
"#;
    let rs = build(&dir, "rust_mod", src, "v10", "rust");
    let tests_exe = dir.join("tests.exe");
    let c = run(
        "rustc",
        &[
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            rs.to_str().unwrap(),
            "-o",
            tests_exe.to_str().unwrap(),
        ],
        &dir,
    );
    assert_ok(&c, "rustc v10 zero-arg tests");
    let r = run(tests_exe.to_str().unwrap(), &["--test-threads=1"], &dir);
    assert_ok(&r, "run v10 zero-arg tests");
    assert!(String::from_utf8_lossy(&r.stdout).contains("test result: ok."));

    let lib_out = dir.join("libprism_r11.rlib");
    let c = run(
        "rustc",
        &[
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--crate-name",
            "prism_r11",
            "-D",
            "warnings",
            rs.to_str().unwrap(),
            "-o",
            lib_out.to_str().unwrap(),
        ],
        &dir,
    );
    assert_ok(&c, "rustc v10 lib");
    let harness = dir.join("harness.rs");
    fs::write(
        &harness,
        r#"
extern crate prism_r11;
#[test]
fn boundaries() {
    let mut slot: u64 = 100_010;
    assert_eq!(prism_r11::z(&mut slot), 5);
    slot = 100_010;
    assert_eq!(prism_r11::prism_fn_6675656c(99999, &mut slot), 0);
    slot = 100_010;
    assert_eq!(prism_r11::prism_fn_6675656c(100000, &mut slot), 0);
}
#[test]
#[should_panic(expected = "Loop bound exceeded")]
fn guard() {
    let mut slot: u64 = 100_010;
    let _ = prism_r11::prism_fn_6675656c(100001, &mut slot);
}
"#,
    )
    .unwrap();
    let harness_exe = dir.join("harness.exe");
    let c = run(
        "rustc",
        &[
            "--edition",
            "2021",
            "--test",
            harness.to_str().unwrap(),
            "--extern",
            format!("prism_r11={}", lib_out.to_str().unwrap()).as_str(),
            "-L",
            dir.to_str().unwrap(),
            "-o",
            harness_exe.to_str().unwrap(),
        ],
        &dir,
    );
    assert_ok(&c, "rustc v10 harness");
    let r = run(harness_exe.to_str().unwrap(), &["--test-threads=1"], &dir);
    assert_ok(&r, "run v10 harness");
}

#[test]
fn r11_python_codegen_edge_cases() {
    let dir = scratch("py");
    let src = r#"
(fn __debug__ ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn unittest ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (+ x 1))
(fn math ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn _prism_loop ((a u32)) -> u32
  (cap none) (pre true) (post true)
  (example (a 3) => 3) (example (a 4) => 4)
  a)
(fn run_loop ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 3) => 3) (example (n 0) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 5) (+ acc i)))
(fn __body ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn __x ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn TestPrism ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn p_x ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn v_x_1 ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn fuel ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn collisions ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 4) (example (x 2) => 6)
  (let ((y u32 x))
    (+ (+ (call p_x 1) (call v_x_1 y))
       (+ (call fuel x) (call __debug__ 1)))))
(fn param_fuel ((fuel u32)) -> u32
  (cap none) (pre true) (post true)
  (example (fuel 1) => 2) (example (fuel 2) => 3)
  (+ fuel (call p_x 1)))
(fn lead0 ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 007) => 007)
  007)
(fn arr_eq ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 0) => true) (example (x 1) => true)
  (== (array 1 2 3) (array 1 2 3)))
(fn negzero ((x u32)) -> bool
  (cap none) (pre true) (post true)
  (example (x 0) => true) (example (x 1) => true)
  (< (/ 1.0 -0.0) 0.0))
(fn nonconst ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 3) => 3) (example (x 0) => 0)
  (+ x 0))
"#;
    let py = build(&dir, "cases", src, "v10", "python");
    let (exe, mut args) = py_cmd();
    args.extend([
        "-m".into(),
        "py_compile".into(),
        py.to_string_lossy().into_owned(),
    ]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    assert_ok(&run(&exe, &refs, &dir), "py_compile cases");
    let r = run_py(&py, &dir);
    assert_ok(&r, "run python cases");
    assert!(String::from_utf8_lossy(&r.stderr).contains("OK"));

    let single_example_src = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1)
  x)
"#;
    let single_example_py = build(&dir, "single_example", single_example_src, "v10", "python");
    let (exe, mut args) = py_cmd();
    args.extend([
        "-m".into(),
        "py_compile".into(),
        single_example_py.to_string_lossy().into_owned(),
    ]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    assert_ok(&run(&exe, &refs, &dir), "py_compile single example");

    let guard_src = r#"
(fn f ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 10) => 10)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 2) (+ acc 1)))
"#;
    let guard_py = build(&dir, "loop_guard", guard_src, "v10", "python");
    let r = run_py(&guard_py, &dir);
    assert!(
        !r.status.success(),
        "loop guard python test unexpectedly passed"
    );
    assert!(
        String::from_utf8_lossy(&r.stderr).contains("Loop bound exceeded"),
        "{}",
        String::from_utf8_lossy(&r.stderr)
    );

    let bound_src = r#"
(fn f ((n u32)) -> u32
  (cap none) (pre true) (post true)
  (example (n 99999) => 0) (example (n 100000) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) acc))
"#;
    let bound_py = build(&dir, "loop_bound", bound_src, "v10", "python");
    let r = run_py(&bound_py, &dir);
    assert_ok(&r, "python loop boundary");
    assert!(String::from_utf8_lossy(&r.stderr).contains("OK"));
}

#[test]
fn r11_stack_budget_regressions() {
    let sneak = r#"
(fn sneak ((x u32)) -> u32
  (cap none)
  (pre (== (bytes-len (let ((b (bytes 70000) b"x")) b)) 1))
  (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
"#;
    expect_code(Profile::SwGb, sneak, None, "E_STACK_BUDGET");

    let boundary_bad = r#"
(fn boundary_bad ((b (bytes 32758))) -> u32
  (cap none) (pre true) (post (<= result 32758))
  (example (b b"OK") => 2) (example (b b"") => 0)
  (bytes-len b))
"#;
    expect_code(Profile::SwGb, boundary_bad, None, "E_STACK_BUDGET");

    let loopf = r#"
(fn loopf ((x u32)) -> (arr u64 1024)
  (cap none) (pre true) (post true)
  (example (x 1) => (array-cap 1024)) (example (x 2) => (array-cap 1024))
  (loop_bounded ((i u32) 0 2) ((acc (arr u64 1024)) (array-cap 1024 0)) (max_steps 10)
    (set-or acc i 1)))
"#;
    expect_code(Profile::SwGb, loopf, None, "E_STACK_BUDGET");

    let mapchain = r#"
(fn cb ((x u64)) -> u64
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
(fn m2 ((a (arr u64 1024))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 1024)) => 0) (example (a (array-cap 1024 1)) => 1024)
  (len (map cb a)))
(fn m1 ((a (arr u64 1024))) -> u32
  (cap none) (pre true) (post true)
  (example (a (array-cap 1024)) => 0) (example (a (array-cap 1024 1)) => 1024)
  (call m2 (map cb a)))
"#;
    expect_code(Profile::SwGb, mapchain, None, "E_STACK_BUDGET");

    let small = r#"
(fn small ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 16) b"OK")) x))
"#;
    let got = codes(Profile::SwGb, small, None);
    assert!(!got.iter().any(|c| c == "E_STACK_BUDGET"), "{:?}", got);
}

#[test]
fn r11_gbnf_and_compact_syntax_regressions() {
    let v09 = prism::gbnf::grammar();
    assert!(!v09.contains("comment ::="));
    assert!(v09.contains("ws ::= [ \\t\\r\\n]*"));
    assert!(v09.contains("ws1 ::= [ \\t\\r\\n]+"));
    assert!(v09.contains("clause ::= cap-clause | pre-clause | post-clause | example-clause"));
    let v10 = prism::v10::gbnf::GRAMMAR_V10;
    let sw = prism::v10::gbnf::GRAMMAR_SW_GB;
    for g in [v09, v10, sw] {
        assert!(!g.contains("comment ::="));
        assert!(!g.contains("comment"));
        assert!(g.contains("ws ::= [ \\t\\r\\n]*"));
        assert!(g.contains("ws1 ::= [ \\t\\r\\n]+"));
    }
    assert!(v10.contains("clause ::="));
    assert!(v10.contains("type ws clause"));
    assert!(sw.contains("type ws cap-clause"));
    assert!(v10.contains("params ::= param (ws param)*"));
    assert!(v10.contains("byte-char ::= [\\x00-\\x09\\x0b\\x0c\\x0e-\\x21\\x23-\\x5b\\x5d-\\x7f]"));
    assert!(v10.contains("\"104857\" [0-6]"));
    assert!(v10.contains("array-capacity ::= [1-9] [0-9]? [0-9]? | \"100\" [0-9]"));
    assert!(v10.contains("loop-bound ::= \"100000\" | [1-9] [0-9]? [0-9]? [0-9]? [0-9]?"));

    let compact = "(fn f((x u32)) -> u32(cap none)(pre true)(post true)(example (x 1) => 1)(example (x 2) => 2)(if true x x))";
    assert!(codes(Profile::V10, compact, None).is_empty());
    assert!(codes(Profile::SwGb, compact, None).is_empty());

    let order = r#"
(fn f ((x u32)) -> u32
  (cap none)
  (post true)
  (pre true)
  (example (x 1) => 1)
  (example (x 2) => 2)
  x)
"#;
    assert!(codes(Profile::V10, order, None).is_empty());
    assert!(codes(Profile::SwGb, order, None).is_empty());

    let raw_del = "(fn f ((b (bytes 8))) -> bool (cap none) (pre true) (post true) (example (b b\"a\u{7f}b\") => true) (example (b b\"\") => false) true)";
    assert!(codes(Profile::V10, raw_del, None).is_empty());

    let bad_bytes = "(fn f ((b (bytes 1048577))) -> u32 (cap none) (pre true) (post true) (example (b b\"\") => 0) 0)";
    assert!(codes(Profile::V10, bad_bytes, None)
        .iter()
        .any(|c| c == "E_BYTES_CAP"));
    let bad_arr = "(fn f ((a (arr u32 1025))) -> u32 (cap none) (pre true) (post true) (example (a (array-cap 1024)) => 0) 0)";
    assert!(codes(Profile::V10, bad_arr, None)
        .iter()
        .any(|c| c == "E_ARRAY_LEN"));
    let bad_loop = "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100001) acc))";
    assert!(codes(Profile::V10, bad_loop, None)
        .iter()
        .any(|c| c == "E_LOOP_BOUND"));
}

#[test]
fn r11_training_script_contract() {
    let dir = scratch("train");
    let script = repo().join("scripts").join("train_cascade_uv_swbg.py");
    let corpus = dir.join("sft.jsonl");
    let response =
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)";
    let rec = serde_json_like_record("v103-test", "v10", response);
    fs::write(&corpus, format!("{}\n", rec)).unwrap();
    let prism = prism_bin();
    let stdlib = repo().join("stdlib");
    let (py_exe, py_pre) = py_cmd();
    let py_out = Command::new(py_exe)
        .args(py_pre)
        .args([
            script.to_str().unwrap(),
            "--stage",
            "verify",
            "--corpus",
            corpus.to_str().unwrap(),
            "--prism-bin",
            prism.to_str().unwrap(),
            "--lib-dir",
            stdlib.to_str().unwrap(),
            "--sample-id",
            "v103-test",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_ok(&py_out, "verify v10 sample id");
    assert!(String::from_utf8_lossy(&py_out.stdout).contains("\"ok\": true"));

    let check = dir.join("check_training.py");
    fs::write(&check, TRAINING_CHECK_PY).unwrap();
    let (exe, pre) = py_cmd();
    let mut args = pre;
    args.extend([
        check.to_string_lossy().into_owned(),
        repo().to_string_lossy().into_owned(),
        prism.to_string_lossy().into_owned(),
        stdlib.to_string_lossy().into_owned(),
    ]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let r = run(&exe, &refs, &dir);
    assert_ok(&r, "python training helpers");
    assert!(String::from_utf8_lossy(&r.stdout).contains("TRAIN_OK"));
}

fn serde_json_like_record(id: &str, profile: &str, response: &str) -> String {
    format!(
        "{{\"id\":\"{}\",\"profile\":\"{}\",\"task\":\"write a verified function\",\"source\":\"compiler-verified-distilled\",\"response\":\"{}\"}}",
        id,
        profile,
        response.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

const TRAINING_CHECK_PY: &str = r#"
import importlib.util
import json
import os
import pathlib
import sys
import tempfile
import types

repo, prism, lib = sys.argv[1:4]
spec = importlib.util.spec_from_file_location(
    "train_cascade_uv_swbg", str(pathlib.Path(repo) / "scripts" / "train_cascade_uv_swbg.py")
)
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
_defaults = m.build_parser().parse_args([])
assert "5500" in _defaults.corpus, _defaults.corpus
assert _defaults.stage == "student" and _defaults.mode == "train" and _defaults.grpo_source == "combined"
assert m.resolve_grpo_sampling(_defaults, "student")["temperature"] == 0.6
assert m.resolve_grpo_sampling(_defaults, "teacher")["temperature"] == 0.7
assert "v10" in m.SYSTEM_PROMPT and "sw-gb" in m.SYSTEM_PROMPT
d = pathlib.Path(tempfile.mkdtemp(prefix="r11_train_"))
good = d / "good.jsonl"
good.write_text(json.dumps({"id": "x", "profile": "v10", "task": "t", "source": "compiler-verified-distilled", "response": "(fn f ((x u32)) -> u32)"}) + "\n", encoding="utf-8")
assert m.validate_sft_corpus(good) == 1
bad = d / "bad.jsonl"
bad.write_text(json.dumps({"id": "x", "profile": "bad", "task": "t", "source": "compiler-verified-distilled", "response": "r"}) + "\n", encoding="utf-8")
try:
    m.validate_sft_corpus(bad)
    raise AssertionError("bad profile accepted")
except RuntimeError:
    pass
cwd = os.getcwd()
os.chdir(str(d))
try:
    ok_src = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)"
    scores = m.prism_check_reward([ok_src, "not prism code"], prism_bin=prism, lib_dir=lib)
    assert scores == [1.0, 0.0], scores
finally:
    os.chdir(cwd)
root = d / "llama"
(root / "build" / "bin").mkdir(parents=True)
exe_cand = root / "build" / "bin" / "llama-quantize.exe"
exe_cand.write_bytes(b"")
plain_cand = root / "build" / "bin" / "llama-quantize"
plain_cand.write_bytes(b"")
found = m.find_llama_tool("llama-quantize", str(root))
assert found in (str(exe_cand), str(plain_cand)), found
calls = []
used_merge = {"v": False}
class Merged:
    def save_pretrained(self, path, safe_serialization=True):
        p = pathlib.Path(path)
        p.mkdir(parents=True, exist_ok=True)
        (p / "config.json").write_text("{}", encoding="utf-8")
class Model:
    def merge_and_unload(self):
        used_merge["v"] = True
        return Merged()
class Tok:
    def save_pretrained(self, path):
        (pathlib.Path(path) / "tokenizer.json").write_text("{}", encoding="utf-8")
orig = (m.remove_hf_cache_for_model, m.ensure_disk_space, m.find_llama_tool, m.run_checked)
m.remove_hf_cache_for_model = lambda *a, **k: calls.append(("remove",))
def fake_disk(path, need, label):
    calls.append(("disk", int(need), label))
m.ensure_disk_space = fake_disk
m.find_llama_tool = lambda name, _d: "tool-" + name
def fake_run(cmd, cwd=None, timeout=300):
    calls.append(("run", list(cmd)))
    if "--outfile" in cmd:
        pathlib.Path(cmd[cmd.index("--outfile") + 1]).write_bytes(b"x" * 64)
    elif len(cmd) >= 4 and not str(cmd[0]).endswith(".py"):
        pathlib.Path(cmd[2]).write_bytes(b"x" * 64)
    return None
m.run_checked = fake_run
args = types.SimpleNamespace(
    output_dir=str(d / "teacher_out"),
    teacher_quant_mode="cache-safe",
    run_quantize=True,
    model_cache_path=str(d / "base"),
    hf_cache_dir=None,
    llama_cpp_dir=None,
)
man = m.run_teacher_export(args, d / "adapter", "base/model", Model(), Tok())
assert used_merge["v"]
assert man["merged_bf16_created"] is False
run_cmds = [x[1] for x in calls if x[0] == "run"]
assert "teacher_export_tmp" in " ".join(run_cmds[0]), run_cmds[0]
assert not (d / "teacher_out" / "teacher_export_tmp").exists()
assert not (d / "teacher_out" / "teacher-f16.gguf").exists()
assert set(man["quants"].keys()) == set(m.TEACHER_QUANT_TYPES)
for entry in calls:
    if entry[0] == "disk":
        assert entry[1] <= 160 * m.GIB, entry
print("TRAIN_OK")
"#;

fn mcp_bin() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_prism-mcp") {
        return PathBuf::from(p);
    }
    let name = if cfg!(windows) {
        "prism-mcp.exe"
    } else {
        "prism-mcp"
    };
    let candidate = repo().join("target").join("debug").join(name);
    if candidate.is_file() {
        return candidate;
    }
    repo().join("target").join("debug").join("prism-mcp")
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpClient {
    fn start(sandbox: &Path) -> (Self, Json) {
        let mut child = Command::new(mcp_bin())
            .args(["--sandbox", sandbox.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn prism-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = McpClient {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        let init = client.request(
            "initialize",
            mcp_json::obj(vec![("protocolVersion", mcp_json::s("2025-06-18"))]),
        );
        writeln!(
            client.stdin,
            "{}",
            mcp_json::to_string(&mcp_json::obj(vec![
                ("jsonrpc", mcp_json::s("2.0")),
                ("method", mcp_json::s("notifications/initialized")),
            ]))
        )
        .unwrap();
        client.stdin.flush().unwrap();
        (client, init)
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let msg = mcp_json::obj(vec![
            ("jsonrpc", mcp_json::s("2.0")),
            ("id", Json::Num(self.next_id.to_string())),
            ("method", mcp_json::s(method)),
            ("params", params),
        ]);
        writeln!(self.stdin, "{}", mcp_json::to_string(&msg)).unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert!(!line.trim().is_empty(), "empty MCP response");
        mcp_json::parse(line.trim()).expect("valid MCP JSON")
    }

    fn call(&mut self, name: &str, args: Json) -> Json {
        let resp = self.request(
            "tools/call",
            mcp_json::obj(vec![("name", mcp_json::s(name)), ("arguments", args)]),
        );
        assert!(
            resp.get("error").is_none(),
            "unexpected RPC error: {:?}",
            resp
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn shell_step(&mut self, step: &str) -> Json {
        let res = self.call(
            "prism_shell_step",
            mcp_json::obj(vec![("step", mcp_json::s(step))]),
        );
        res.get("structuredContent").cloned().expect("structured")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

fn jstr<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or("")
}

fn first_error_code(res: &Json) -> String {
    let sc = res.get("structuredContent").expect("structuredContent");
    sc.get("errors")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .map(|e| jstr(e, "code").to_string())
        .unwrap_or_default()
}

#[test]
fn r11_mcp_undo_taint_version_and_error_consistency() {
    let dir = scratch("mcp");
    let sandbox = dir.join("sandbox");
    fs::create_dir_all(&sandbox).unwrap();
    fs::write(sandbox.join("a.txt"), "orig").unwrap();
    fs::write(
        sandbox.join("a.prism"),
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)\n",
    )
    .unwrap();
    fs::write(sandbox.join("out.py"), "OLD\n").unwrap();

    let (mut client, init) = McpClient::start(&sandbox);
    let server_info = init
        .get("result")
        .and_then(|r| r.get("serverInfo"))
        .expect("serverInfo");
    assert_eq!(jstr(server_info, "name"), "prism-mcp");
    assert_eq!(jstr(server_info, "version"), "1.0.0");

    let list = client.request("tools/list", mcp_json::obj(vec![]));
    let names: Vec<String> = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|t| jstr(t, "name").to_string())
        .collect();
    assert!(names.contains(&"prism_undo".to_string()), "{:?}", names);

    let missing = client.call("prism_run", mcp_json::obj(vec![]));
    assert_eq!(missing.get("isError").and_then(Json::as_bool), Some(true));
    assert_eq!(first_error_code(&missing), "E_TOOL_ARGS");
    let missing_sc = missing.get("structuredContent").unwrap();
    let hint = missing_sc
        .get("errors")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .map(|e| jstr(e, "hint"))
        .unwrap_or("");
    assert!(!hint.is_empty());

    let v10_map = client.call(
        "prism_inspect_map",
        mcp_json::obj(vec![
            (
                "code",
                mcp_json::s("(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)"),
            ),
            ("profile", mcp_json::s("v10")),
        ]),
    );
    assert_eq!(v10_map.get("isError").and_then(Json::as_bool), Some(false));
    let v10_sc = v10_map
        .get("structuredContent")
        .expect("v10 map structuredContent");
    assert_eq!(jstr(v10_sc, "profile"), "v10");

    let r = client.shell_step("(step (write-file \"new.txt\" \"hello\"))");
    assert_eq!(jstr(&r, "status"), "ok");
    let r = client.shell_step("(step (write-file \"a.txt\" \"changed\"))");
    assert_eq!(jstr(&r, "status"), "ok");
    let r = client.shell_step("(step (read-file \"new.txt\"))");
    assert_eq!(jstr(&r, "status"), "ok");
    assert_eq!(r.get("tainted").and_then(Json::as_bool), Some(true));
    let blocked = client.shell_step("(step (write-file \"new.txt\" \"blocked\"))");
    assert_eq!(jstr(&blocked, "code"), "E_SESSION_TAINT");
    assert_eq!(blocked.get("ok").and_then(Json::as_bool), Some(false));
    let step_errs = blocked
        .get("errors")
        .and_then(Json::as_arr)
        .expect("shell errors");
    assert_eq!(jstr(&step_errs[0], "code"), "E_SESSION_TAINT");
    assert!(!jstr(&step_errs[0], "hint").is_empty());
    let undo_blocked = client.shell_step("(step (undo-session))");
    assert_eq!(jstr(&undo_blocked, "status"), "error");
    assert_eq!(jstr(&undo_blocked, "code"), "E_SESSION_TAINT");
    assert_eq!(
        fs::read_to_string(sandbox.join("new.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        fs::read_to_string(sandbox.join("a.txt")).unwrap(),
        "changed"
    );
    let reset = client.shell_step("(step (reset-taint))");
    assert_eq!(jstr(&reset, "code"), "E_TAINT_RESET_DENIED");

    let b = run(
        prism_bin().to_str().unwrap(),
        &["build", "a.prism", "-o", "out.py", "--target", "python"],
        &sandbox,
    );
    assert_ok(&b, "cli build for mcp undo");
    assert_ne!(fs::read_to_string(sandbox.join("out.py")).unwrap(), "OLD\n");
    let built = fs::read_to_string(sandbox.join("out.py")).unwrap();
    let undone = client.call("prism_undo", mcp_json::obj(vec![]));
    assert_eq!(undone.get("isError").and_then(Json::as_bool), Some(true));
    assert_eq!(first_error_code(&undone), "E_SESSION_TAINT");
    assert_eq!(fs::read_to_string(sandbox.join("out.py")).unwrap(), built);
    assert!(sandbox.join("out.py.manifest.json").exists());
    client.finish();
}
