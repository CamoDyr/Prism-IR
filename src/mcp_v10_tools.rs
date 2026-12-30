//! MCP `prism_run` support for v10 and sw-gb profiles.

use std::fs;
use std::path::Path;

use crate::mcp_exec;
use crate::mcp_json::{b, obj, s};
use crate::mcp_run_exec::execute_run;
use crate::mcp_tools::{error_outcome, explain_summary, simple_error, ToolContext, ToolOutcome};
use crate::v10::profile::Profile;

pub fn run_v10(
    ctx: &ToolContext,
    profile: Profile,
    code: &str,
    target: &str,
    lib: Option<&Path>,
) -> Result<ToolOutcome, String> {
    let effective = if profile.is_sw_gb() {
        match target {
            "rust" | "rust-nostd" => "rust-nostd",
            "python" => {
                return Ok(simple_error(
                    "profile",
                    "E_PROFILE_TARGET",
                    "profile sw-gb does not support target python",
                    "Use target 'rust' or 'rust-nostd' for sw-gb.",
                ))
            }
            _ => return Err("argument 'target' must be 'rust', 'rust-nostd', or 'python'".into()),
        }
    } else {
        match target {
            "python" => "python",
            "rust" => "rust",
            "rust-nostd" => {
                return Ok(simple_error(
                    "profile",
                    "E_PROFILE_TARGET",
                    "target rust-nostd requires profile sw-gb",
                    "Use --profile sw-gb or target rust.",
                ))
            }
            _ => return Err("argument 'target' must be 'python', 'rust', or 'rust-nostd'".into()),
        }
    };
    let checked = crate::v10::check::check_source(profile, code, lib);
    if !checked.diagnostics.is_empty() {
        return Ok(error_outcome("check", &checked.diagnostics));
    }
    let report = crate::v10::check::explain_source(profile, code, lib);
    if !report.ok {
        return Ok(error_outcome("explain", &report.diagnostics));
    }
    let explain = explain_summary(&report);
    let generated = if effective == "python" {
        crate::v10::cg::py::generate(&checked.module)
    } else {
        crate::v10::cg::rust::generate(profile, &checked.module)
    };
    let workdir = match mcp_exec::create_workdir(&ctx.sandbox_root) {
        Ok(d) => d,
        Err(e) => {
            return Ok(simple_error(
                "build",
                "E_IO",
                &e,
                "Check that the sandbox directory is writable.",
            ))
        }
    };
    let file_name = if effective == "python" {
        "main.py"
    } else {
        "main.rs"
    };
    let out_path = workdir.join(file_name);
    if let Err(e) = fs::write(&out_path, generated.as_bytes()) {
        mcp_exec::cleanup_workdir(&workdir);
        return Ok(simple_error(
            "build",
            "E_IO",
            &format!("cannot write generated source: {}", e),
            "Check sandbox permissions.",
        ));
    }
    let exec_res = execute_run(effective, &out_path, &workdir, ctx);
    mcp_exec::cleanup_workdir(&workdir);
    let exec = exec_res?;
    if exec.is_error {
        return Ok(exec);
    }
    let structured = obj(vec![
        ("ok", b(true)),
        ("status", s("ok")),
        ("profile", s(profile.as_str())),
        ("target", s(effective)),
        ("stage", s("done")),
        ("explain", explain),
        ("run", exec.structured),
    ]);
    let text = crate::mcp_json::to_string(&structured);
    Ok(ToolOutcome {
        is_error: false,
        text,
        structured,
    })
}
