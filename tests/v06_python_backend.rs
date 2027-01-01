//! Integration tests for the `--target python` backend (v0.6 semantics parity).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{prism, root, tmp_path, write_tmp};

fn python_invocation() -> (String, Vec<String>) {
    for (exe, args) in [
        ("python", vec![]),
        ("python3", vec![]),
        ("py", vec!["-3.12"]),
        ("py", vec!["-3"]),
    ] {
        let ok = Command::new(exe)
            .args(&args)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return (
                exe.to_string(),
                args.into_iter().map(String::from).collect(),
            );
        }
    }
    panic!("python interpreter not found");
}

fn run_python(script: &Path, cwd: &Path) -> Output {
    let (exe, args) = python_invocation();
    Command::new(exe)
        .args(&args)
        .arg(script)
        .current_dir(cwd)
        .output()
        .expect("run python")
}

fn run_python_with_arg(script: &Path, cwd: &Path, arg: &Path) -> Output {
    let (exe, args) = python_invocation();
    Command::new(exe)
        .args(&args)
        .arg(script)
        .arg(arg)
        .current_dir(cwd)
        .output()
        .expect("run python")
}

fn workdir(name: &str) -> PathBuf {
    let dir = tmp_path(&format!("v06_py_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_python(name: &str, src: &Path, lib_dir: Option<&Path>) -> (PathBuf, PathBuf) {
    let dir = workdir(name);
    let out = dir.join(format!("{}.py", name));
    let manifest = PathBuf::from(format!("{}.manifest.json", out.display()));
    let mut args: Vec<String> = vec![
        "build".into(),
        src.to_string_lossy().into_owned(),
        "-o".into(),
        out.to_string_lossy().into_owned(),
        "--target".into(),
        "python".into(),
    ];
    if let Some(lib) = lib_dir {
        args.push("--lib-dir".into());
        args.push(lib.to_string_lossy().into_owned());
    }
    let argv: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (code, stdout) = prism(&argv);
    assert_eq!(code, Some(0), "build failed: {}", stdout);
    assert!(out.is_file(), "missing python output");
    assert!(manifest.is_file(), "missing python manifest");
    (out, manifest)
}

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn python_backend_cli_manifest_and_examples_pass() {
    let src = root().join("examples").join("accuracy.prism");
    let (out, manifest) = build_python("accuracy", &src, None);
    let code = fs::read_to_string(&out).unwrap();
    for needle in [
        "fuel: list[int]",
        "fuel = [100_000]",
        "PRISM_DEFAULT_FUEL = 100_000",
        "PRISM_MAX_CALL_DEPTH = 64",
        "PRISM_MAX_FILE_BYTES = 1_048_576",
        "PRISM_MAX_TOTAL_WRITE_BYTES = 5_242_880",
        "Prism-IR fuel exhausted",
        "Prism-IR call depth exceeded (max_call_depth = 64)",
        "class _PrismCallGuard",
        "import os, pathlib, stat, tempfile",
        "import math",
        "import unittest",
        "class _PrismExamplesTest",
        "def test_accuracy_examples",
        "if __name__ == \"__main__\":",
    ] {
        assert!(code.contains(needle), "python output missing {}", needle);
    }
    let manifest_text = fs::read_to_string(&manifest).unwrap();
    assert!(manifest_text.contains("\"schema_version\":\"1.1\""));
    assert!(manifest_text.contains("\"compiler_version\":\"0.4.1\""));
    let hash = prism::sha256::sha256_hex(code.as_bytes());
    assert!(manifest_text.contains("\"target\":\"python\""));
    assert!(manifest_text.contains(&format!("\"code_sha256\":\"{}\"", hash)));
    assert!(!manifest_text.contains("\"rust_sha256\""));
    let cwd = workdir("accuracy_run");
    let run = run_python(&out, &cwd);
    assert!(run.status.success(), "{}", combined(&run));
    assert!(combined(&run).contains("OK"));

    let (bad_code, bad_out) = prism(&[
        "build",
        "examples/accuracy.prism",
        "-o",
        "target/test-tmp/v06_bad_target.py",
        "--target",
        "ruby",
    ]);
    assert_eq!(bad_code, Some(2));
    assert!(bad_out.contains("\"code\":\"E_USAGE\""));
}

#[test]
fn python_backend_runs_valid_fixtures_and_lel() {
    let cases: Vec<(&str, PathBuf, Option<PathBuf>)> = vec![
        (
            "loop",
            root().join("fixtures/valid/loop_accumulators.prism"),
            None,
        ),
        ("if_ret", root().join("fixtures/valid/if_ret.prism"), None),
        (
            "call",
            root().join("fixtures/valid/call_composition.prism"),
            None,
        ),
        (
            "arith",
            root().join("fixtures/valid/arithmetic.prism"),
            None,
        ),
        ("strings", root().join("fixtures/valid/strings.prism"), None),
        (
            "lel_ok",
            root().join("fixtures/v04/lel_ok.prism"),
            Some(root().join("stdlib")),
        ),
        (
            "fs_write",
            root().join("fixtures/valid/fs_write_actions.prism"),
            None,
        ),
        (
            "fs_read",
            root().join("fixtures/valid/fs_read_actions.prism"),
            None,
        ),
    ];
    for (name, src, lib) in cases {
        let (out, _) = build_python(name, &src, lib.as_deref());
        let cwd = workdir(&format!("{}_run", name));
        let note_dir = cwd.join("sandbox").join("verify_fixtures");
        fs::create_dir_all(&note_dir).unwrap();
        fs::write(note_dir.join("note.txt"), "hello prism").unwrap();
        let run = run_python(&out, &cwd);
        assert!(run.status.success(), "{} failed:\n{}", name, combined(&run));
    }
    let cwd = workdir("fs_write_check");
    let (out, _) = build_python(
        "fs_write_check",
        &root().join("fixtures/valid/fs_write_actions.prism"),
        None,
    );
    let run = run_python(&out, &cwd);
    assert!(run.status.success(), "{}", combined(&run));
    assert_eq!(
        fs::read_to_string(cwd.join("sandbox/notes/out.txt")).unwrap(),
        "hello prism"
    );
}

#[test]
fn python_backend_fuel_and_depth_limits_are_enforced() {
    let fuel_src = r#"
(fn inc ((x u32)) -> u32
  (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))
(fn burn ((n u32)) -> u32
  (cap none) (pre (<= n 100000)) (post true) (example (n 100000) => 100000)
  (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 100000) (call inc acc)))
"#;
    let src = write_tmp("v06_py_fuel.prism", fuel_src);
    let (out, _) = build_python("fuel", &src, None);
    let cwd = workdir("fuel_run");
    let run = run_python(&out, &cwd);
    assert!(!run.status.success());
    assert!(
        combined(&run).contains("Prism-IR fuel exhausted"),
        "{}",
        combined(&run)
    );

    let mut depth_src = String::new();
    for i in 0..65 {
        let body = if i == 64 {
            "x".to_string()
        } else {
            format!("(call step{} x)", i + 1)
        };
        depth_src.push_str(&format!(
            "(fn step{} ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) {})\n",
            i, body
        ));
    }
    let depth_src_path = write_tmp("v06_py_depth.prism", &depth_src);
    let (out, _) = build_python("depth", &depth_src_path, None);
    let cwd = workdir("depth_run");
    let run = run_python(&out, &cwd);
    assert!(!run.status.success());
    assert!(
        combined(&run).contains("Prism-IR call depth exceeded (max_call_depth = 64)"),
        "{}",
        combined(&run)
    );
}

#[test]
fn python_backend_sandbox_quotas_and_escape_guard() {
    let src = r#"
(fn pw ((path str) (s str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (path "notes/py_w.txt") (s "ok") => true)
  (write-file path s))
(fn pa ((path str) (s str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (path "notes/py_a.txt") (s "ok") => true)
  (append-file path s))
(fn pr ((path str)) -> str
  (cap fs_read) (pre true) (post true)
  (example (path "notes/py_w.txt") => "ok")
  (read-file path))
(fn pe ((path str)) -> bool
  (cap fs_read) (pre true) (post true)
  (example (path "notes/py_w.txt") => true)
  (file-exists path))
"#;
    let src_path = write_tmp("v06_py_sandbox.prism", src);
    let (out, _) = build_python("sandbox", &src_path, None);
    let cwd = workdir("sandbox_run");
    let runner = cwd.join("runner.py");
    let runner_src = r#"
import importlib.util, math, pathlib, sys
spec = importlib.util.spec_from_file_location("m", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
def f(): return [100_000]
# examples are not run on import; exercise the sandbox helpers via functions
big = "a" * 1_048_577
assert m.pw("notes/py_w.txt", big, f()) is False
assert not (pathlib.Path("sandbox") / "notes" / "py_w.txt").exists()
assert m.pw("notes/py_w.txt", "a" * 1_048_576, f()) is True
assert m.pa("notes/py_a.txt", "b" * 600_000, f()) is True
assert m.pa("notes/py_a.txt", "b" * 600_000, f()) is False
assert (pathlib.Path("sandbox") / "notes" / "py_a.txt").stat().st_size == 600_000
# total quota: 1_048_576 + 600_000 + 3*1_000_000 + 594_304 = 5_242_880
assert m.pw("notes/py_w.txt", "c" * 1_000_000, f()) is True
assert m.pw("notes/py_w.txt", "c" * 1_000_000, f()) is True
assert m.pw("notes/py_w.txt", "c" * 1_000_000, f()) is True
assert m.pw("notes/py_w.txt", "c" * 594_304, f()) is True
assert m.pw("notes/py_w.txt", "x", f()) is False
assert m.pr("notes/py_w.txt", f()) == "c" * 594_304
# read cap
notes = pathlib.Path("sandbox") / "notes"
notes.mkdir(parents=True, exist_ok=True)
(notes / "big_read.txt").write_bytes(b"d" * 1_048_577)
assert m.pr("notes/big_read.txt", f()) == ""
assert m.pe("notes/big_read.txt", f()) is True
# traversal / absolute / drive / backslash escape
assert m.pw("../escape.txt", "x", f()) is False
assert not pathlib.Path("escape.txt").exists()
assert m.pr("../notes/py_w.txt", f()) == ""
assert m.pw("/tmp/escape.txt", "x", f()) is False
assert m.pw("notes\\escape.txt", "x", f()) is False
assert m.pw("C:/escape.txt", "x", f()) is False
print("SANDBOX_OK")
"#;
    fs::write(&runner, runner_src).unwrap();
    let run = run_python_with_arg(&runner, &cwd, &out);
    assert!(run.status.success(), "{}", combined(&run));
    assert!(combined(&run).contains("SANDBOX_OK"));
}

#[test]
fn python_backend_checked_arithmetic_contracts_and_loop_semantics() {
    let src = r#"
(fn idiv ((a i64) (b i64)) -> i64
  (cap none) (pre (!= b 0)) (post true)
  (example (a -7) (b 2) => -3) (example (a 7) (b -2) => -3)
  (/ a b))
(fn inc ((x i64)) -> i64
  (cap none) (pre true) (post (>= result x))
  (example (x 1) => 2) (+ x 1))
(fn guard ((x i64)) -> i64
  (cap none) (pre (> x 0)) (post (>= result 1))
  (example (x 5) => 5) x)
(fn fdiv ((a f64) (b f64)) -> f64
  (cap none) (pre true) (post true)
  (example (a 1.0) (b 2.0) => 0.5) (/ a b))
"#;
    let src_path = write_tmp("v06_py_semantics.prism", src);
    let (out, _) = build_python("semantics", &src_path, None);
    let cwd = workdir("semantics_run");
    let run = run_python(&out, &cwd);
    assert!(run.status.success(), "{}", combined(&run));
    let runner = cwd.join("runner.py");
    let runner_src = r#"
import importlib.util, math, sys
spec = importlib.util.spec_from_file_location("m", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
def f(): return [100_000]
assert m.idiv(-7, 2, f()) == -3
assert m.idiv(7, -2, f()) == -3
assert m.idiv(-7, -2, f()) == 3
try:
    m.guard(0, f())
    raise SystemExit("precondition did not fail")
except AssertionError as exc:
    assert "Precondition failed: (> x 0)" in str(exc), str(exc)
try:
    m.inc(9223372036854775807, f())
    raise SystemExit("overflow did not fail")
except RuntimeError as exc:
    assert "Prism-IR add failure" in str(exc), str(exc)
assert math.isinf(m.fdiv(1.0, 0.0, f()))
assert math.isnan(m.fdiv(0.0, 0.0, f()))
print("SEMANTICS_OK")
"#;
    let _ = fs::remove_file(&runner);
    fs::write(&runner, runner_src).unwrap();
    let r = run_python_with_arg(&runner, &cwd, &out);
    assert!(r.status.success(), "{}", combined(&r));
    assert!(combined(&r).contains("SEMANTICS_OK"));
}
