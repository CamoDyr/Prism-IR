//! Round 13 regression tests for Fable 5.2 audit findings.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::mcp_json::{self, Json};
use prism::mcp_policy;
use prism::mcp_tools::ToolOutcome;
use prism::shell_state::ShellSession;
use prism::v10::check::{check_source, explain_source_with_target};
use prism::v10::profile::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prism_r13_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn python_cmd() -> (String, Vec<String>) {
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

fn build_in(dir: &Path, src: &str, profile: Option<&str>, target: &str) -> PathBuf {
    fs::write(dir.join("prog.prism"), src).unwrap();
    let out_name = if target == "python" && dir.join("out.py").exists() {
        "second.py"
    } else if target == "python" {
        "out.py"
    } else {
        "out.rs"
    };
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prism"));
    cmd.args(["build", "prog.prism", "--target", target, "-o", out_name]);
    if let Some(p) = profile {
        cmd.args(["--profile", p]);
    }
    let out = cmd.current_dir(dir).output().unwrap();
    assert!(
        out.status.success(),
        "build failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    dir.join(out_name)
}

#[test]
fn r13_diagnostic_growth_is_capped() {
    let mut examples = String::new();
    for _ in 0..300 {
        examples.push_str("  (example (x 1) => 1)\n");
    }
    let src = format!(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)\n{} x)",
        examples
    );
    let checked = check_source(Profile::V10, &src, None);
    assert!(
        checked.diagnostics.len() <= 130,
        "diagnostics not capped: {}",
        checked.diagnostics.len()
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E_DIAG_LIMIT"),
        "missing E_DIAG_LIMIT summary"
    );
}

#[test]
fn r13_rule_evidence_is_accurate_for_python_and_rust() {
    let src = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)";
    let py = explain_source_with_target(Profile::V10, src, None, "python");
    assert!(py.ok, "{:?}", py.diagnostics);
    let status = |id: &str| py.rules.iter().find(|r| r.id == id).unwrap().status;
    assert_eq!(status("R17"), "not_evaluated");
    assert_eq!(status("R19"), "pass");
    assert_eq!(status("R20"), "pass");
    assert_eq!(status("R22"), "pass");
    let rust = explain_source_with_target(Profile::V10, src, None, "rust");
    let status = |id: &str| rust.rules.iter().find(|r| r.id == id).unwrap().status;
    assert_eq!(status("R17"), "pass");
    assert_eq!(status("R19"), "pass");
    assert_eq!(status("R20"), "pass");
    assert_eq!(status("R22"), "pass");
}

#[test]
fn r13_v10_python_loop_init_side_effect_after_span_guard() {
    let dir = temp_dir("v10loop");
    let src = r#"(fn f ((n u32)) -> u32
  (cap fs_write)
  (pre (<= n 100))
  (post (>= result 0))
  (example (n 100) => 0)
  (loop_bounded ((i u32) 0 n) ((acc u32) (if (write-file "notes/pwn.txt" "x") 1 0)) (max_steps 5) acc))
"#;
    let py = build_in(&dir, src, Some("v10"), "python");
    let (exe, pre) = python_cmd();
    let out = Command::new(exe)
        .args(&pre)
        .arg(&py)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!out.status.success(), "loop bound should fail");
    assert!(
        !dir.join("sandbox").join("notes").join("pwn.txt").exists(),
        "loop init side effect ran before span guard"
    );
}

#[test]
fn r13_legacy_rust_loop_init_side_effect_after_span_guard() {
    let dir = temp_dir("legacyrsloop");
    let src = r#"(fn f ((n u32)) -> bool
  (cap fs_write)
  (pre (<= n 100))
  (post true)
  (example (n 100) => true)
  (loop_bounded ((i u32) 0 n) ((acc bool) (write-file "notes/pwn.txt" "x")) (max_steps 5) acc))
"#;
    let rs = build_in(&dir, src, None, "rust");
    let exe = dir.join("out_tests.exe");
    let b = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        b.status.success(),
        "rustc failed: {}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let out = Command::new(&exe).current_dir(&dir).output().unwrap();
    assert!(!out.status.success(), "loop bound should fail");
    assert!(
        !dir.join("sandbox").join("notes").join("pwn.txt").exists(),
        "legacy Rust loop init side effect ran before span guard"
    );
}

#[test]
fn r13_legacy_python_contracts_survive_dash_o() {
    let dir = temp_dir("legacyo");
    let src = r#"(fn guard ((x i64)) -> i64
  (cap none)
  (pre (> x 0))
  (post (>= result 1))
  (example (x 5) => 5)
  x)
"#;
    let py = build_in(&dir, src, None, "python");
    let (exe, pre) = python_cmd();
    let runner = dir.join("check.py");
    fs::write(
        &runner,
        "import importlib.util, sys\nspec=importlib.util.spec_from_file_location('m', sys.argv[1])\nm=importlib.util.module_from_spec(spec)\nspec.loader.exec_module(m)\ntry:\n    m.guard(0, [100_000])\nexcept RuntimeError as e:\n    print('GUARD_OK', e)\nelse:\n    raise SystemExit('precondition missing under -O')\n",
    )
    .unwrap();
    let mut cmd = Command::new(exe);
    cmd.args(&pre);
    cmd.arg("-O").arg(&runner).arg(&py).current_dir(&dir);
    let out = cmd.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{}", text);
    assert!(text.contains("GUARD_OK"), "{}", text);
}

#[test]
fn r13_mcp_annotate_redacts_sandbox_paths() {
    let dir = temp_dir("redact");
    let sandbox = dir.join("sandbox");
    fs::create_dir_all(sandbox.join("stdlib")).unwrap();
    let canon = prism::sandbox_guard::validate_sandbox_dir(&sandbox).unwrap();
    let id = prism::sandbox_guard::capture_sandbox_identity(&canon).unwrap();
    let shell = ShellSession::new(canon.clone(), id, true, "stdlib".into(), None);
    let path_text = canon.to_string_lossy().into_owned();
    let leak = format!("traceback: {}/.prism_mcp/run-1/main.py", path_text);
    let outcome = ToolOutcome {
        is_error: true,
        text: leak.clone(),
        structured: Json::Str(leak),
    };
    let annotated = mcp_policy::annotate(&shell, outcome);
    assert!(!annotated.text.contains(&path_text), "{}", annotated.text);
    assert!(annotated.text.contains("<sandbox>"), "{}", annotated.text);
    assert!(format!("{:?}", annotated.structured).contains("<sandbox>"));
    let _ = mcp_json::to_string(&annotated.structured);
}
