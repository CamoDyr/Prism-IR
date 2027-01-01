//! Execution helper for the MCP `prism_run` tool.

use std::process::Command;
use std::time::Duration;

use crate::mcp_exec::{self, ExecResult};
use crate::mcp_json::{self, n, obj, s, Json};
use crate::mcp_tools::{simple_error, trunc, ToolContext, ToolOutcome};

fn truncate_output(e: &ExecResult) -> (String, String) {
    (trunc(&e.stdout, 2000), trunc(&e.stderr, 2000))
}

fn spawned_error(e: &ExecResult) -> ToolOutcome {
    let mut out = simple_error(
        "run",
        "E_TOOL_DENIED",
        e.error.as_deref().unwrap_or("spawned process failed"),
        "Ensure the platform process-tree containment facility is available.",
    );
    if let Json::Obj(items) = &mut out.structured {
        items.push(("spawned".into(), crate::mcp_json::b(true)));
    }
    out.text = mcp_json::to_string(&out.structured);
    out
}

pub(crate) fn execute_run(
    target: &str,
    out_path: &std::path::Path,
    workdir: &std::path::Path,
    ctx: &ToolContext,
) -> Result<ToolOutcome, String> {
    if target == "python" {
        let mut cmd = Command::new(&ctx.python.0);
        cmd.args(&ctx.python.1).arg(out_path);
        mcp_exec::apply_safe_env(&mut cmd);
        let res = mcp_exec::run_command(&mut cmd, workdir, Duration::from_secs(30))?;
        if res.error.is_some() {
            return Ok(spawned_error(&res));
        }
        if res.timed_out {
            return Ok(simple_error(
                "run",
                "E_TIMEOUT",
                "Python execution timed out after 30s",
                "Avoid non-terminating loops; fuel/depth guards should trigger before the timeout.",
            ));
        }
        if res.success() {
            let (so, se) = truncate_output(&res);
            Ok(ToolOutcome {
                is_error: false,
                text: String::new(),
                structured: obj(vec![
                    ("exit_code", n(0)),
                    ("stdout", s(&so)),
                    ("stderr", s(&se)),
                ]),
            })
        } else {
            let (so, se) = truncate_output(&res);
            let msg = trunc(&res.combined(), 900);
            let mut out = simple_error(
                "run",
                "E_TEST",
                &msg,
                "Fix the module so the generated example tests pass.",
            );
            if let Json::Obj(items) = &mut out.structured {
                items.push(("stdout".into(), s(&so)));
                items.push(("stderr".into(), s(&se)));
                items.push(("exit_code".into(), n(res.code.unwrap_or(-1) as i64)));
            }
            out.text = mcp_json::to_string(&out.structured);
            Ok(out)
        }
    } else {
        let exe = workdir.join(if cfg!(windows) {
            "main_tests.exe"
        } else {
            "main_tests"
        });
        let mut cmd = Command::new("rustc");
        cmd.args(["--edition", "2021", "--test", "-D", "warnings"])
            .arg(out_path)
            .arg("-o")
            .arg(&exe);
        mcp_exec::apply_safe_env(&mut cmd);
        // rustc's MSVC linker discovery on Windows needs the base drive variable.
        #[cfg(windows)]
        if let Some(drive) = std::env::var_os("SYSTEMDRIVE") {
            cmd.env("SYSTEMDRIVE", drive);
        }
        let build = mcp_exec::run_command(&mut cmd, workdir, Duration::from_secs(60))?;
        if build.error.is_some() {
            return Ok(spawned_error(&build));
        }
        if build.timed_out || !build.success() || !exe.is_file() {
            let msg = if build.timed_out {
                "rustc timed out".to_string()
            } else {
                trunc(&build.combined(), 900)
            };
            return Ok(simple_error(
                "rustc",
                "E_RUSTC",
                &msg,
                "Fix the generated Rust compilation error.",
            ));
        }
        let mut run = Command::new(&exe);
        run.arg("--test-threads=1");
        mcp_exec::apply_safe_env(&mut run);
        let res = mcp_exec::run_command(&mut run, workdir, Duration::from_secs(30))?;
        if res.error.is_some() {
            return Ok(spawned_error(&res));
        }
        if res.timed_out {
            return Ok(simple_error(
                "run",
                "E_TIMEOUT",
                "Rust test binary timed out after 30s",
                "Avoid non-terminating loops.",
            ));
        }
        let (so, se) = truncate_output(&res);
        if res.success() {
            Ok(ToolOutcome {
                is_error: false,
                text: String::new(),
                structured: obj(vec![
                    ("exit_code", n(0)),
                    ("stdout", s(&so)),
                    ("stderr", s(&se)),
                ]),
            })
        } else {
            let msg = trunc(&res.combined(), 900);
            let mut out = simple_error(
                "run",
                "E_TEST",
                &msg,
                "Fix the module so the generated example tests pass.",
            );
            if let Json::Obj(items) = &mut out.structured {
                items.push(("stdout".into(), s(&so)));
                items.push(("stderr".into(), s(&se)));
                items.push(("exit_code".into(), n(res.code.unwrap_or(-1) as i64)));
            }
            out.text = mcp_json::to_string(&out.structured);
            Ok(out)
        }
    }
}
