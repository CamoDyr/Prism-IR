//! Mutation-hardening regression tests for the v0.8 mutation audit.
//!
//! Covers three survivors found in round 1:
//! - M09: Python `_prism_fuel_charge` must reject fuel == 0 (`<= 0`, not `< 0`).
//! - M12: standalone shell metacharacters (`&`, `$`) and NUL must be rejected.
//! - M15: `validate_args` must reject arguments above `max_args`.

mod common;

use std::fs;
use std::process::Command;

use common::tmp_path;
use prism::exec_guard::{validate_args, ToolSpec};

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

fn tool_spec(max_args: usize) -> ToolSpec {
    ToolSpec {
        name: "git".to_string(),
        binary: "git".to_string(),
        subcommands: vec![vec!["status".to_string()]],
        flags: Vec::new(),
        allow_positional: true,
        max_args,
    }
}

#[test]
fn v08_python_fuel_zero_boundary_is_exhausted() {
    let src = "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)";
    let compiled = prism::compile_source_with_target(
        src,
        None,
        prism::diagnostics::DiagMode::Full,
        prism::Backend::Python,
    )
    .expect("python backend compiles");
    let dir = tmp_path("v08_mut_python_fuel");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("v08_mut_fuel_boundary.py"), &compiled.rust).unwrap();

    let script = r#"
import v08_mut_fuel_boundary as m
fuel = [1]
m._prism_fuel_charge(fuel, "probe")
assert fuel == [0], fuel
try:
    m._prism_fuel_charge(fuel, "probe")
except RuntimeError as exc:
    assert "Prism-IR fuel exhausted" in str(exc), exc
else:
    raise SystemExit("zero fuel must be rejected")
print("ok")
"#;
    let (exe, args) = python_invocation();
    let out = Command::new(exe)
        .args(&args)
        .arg("-c")
        .arg(script)
        .current_dir(&dir)
        .output()
        .expect("run python");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "fuel boundary test failed: {}", text);
    assert!(text.contains("ok"), "{}", text);
}

#[test]
fn v08_standalone_shell_metacharacters_rejected() {
    let spec = tool_spec(8);
    assert!(validate_args(&spec, &["status".to_string(), "safe-name".to_string()]).is_ok());
    for bad in ["a&b", "a$b", "a\0b"] {
        let err = validate_args(&spec, &["status".to_string(), bad.to_string()])
            .expect_err("shell metacharacter must be denied");
        assert_eq!(err.code, "E_TOOL_DENIED", "arg={:?}", bad);
    }
}

#[test]
fn v08_exec_tool_max_args_is_enforced() {
    let spec = tool_spec(2);
    assert!(validate_args(&spec, &["status".to_string()]).is_ok());
    assert!(validate_args(&spec, &["status".to_string(), "a".to_string()]).is_ok());
    let err = validate_args(
        &spec,
        &["status".to_string(), "a".to_string(), "b".to_string()],
    )
    .expect_err("max_args overflow must be denied");
    assert_eq!(err.code, "E_TOOL_DENIED");
    assert!(
        err.message.contains("at most 2 arguments"),
        "{}",
        err.message
    );
}
