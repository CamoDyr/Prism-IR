//! External tool and run-ir step execution plus the MCP `prism_shell_step` wrapper.

use crate::exec_guard;
use crate::mcp_json::{self, arr, b, n, obj, s, Json};
use crate::mcp_tools::{self, ToolContext, ToolOutcome};
use crate::shell_state::ShellSession;

pub const FUEL_EXEC: u64 = 1_000;
pub const FUEL_RUN_IR: u64 = 2_000;

fn extract_error(structured: &Json) -> Option<(String, String)> {
    let errors = structured.get("errors")?.as_arr()?;
    let first = errors.first()?;
    let code = first.get("code")?.as_str()?.to_string();
    let message = first
        .get("message")
        .and_then(Json::as_str)
        .unwrap_or("run-ir failed")
        .to_string();
    Some((code, message))
}

impl ShellSession {
    pub(crate) fn step_exec(&mut self, tool: &str, args: &[String]) -> String {
        if let Some(err) = self.taint_gate() {
            return err;
        }
        if self.fuel_left < FUEL_EXEC {
            return self.err_json("E_FUEL_EXHAUSTED", "Session fuel exhausted");
        }
        let Some(config) = self.tools.clone() else {
            return self.err_json(
                "E_TOOL_DENIED",
                "External tool execution is disabled (launch with --tools-config)",
            );
        };
        match exec_guard::exec_tool_in_sandbox(
            &config,
            &self.sandbox_root,
            &self.sandbox_id,
            tool,
            args,
        ) {
            Ok(out) => {
                self.fuel_left -= FUEL_EXEC;
                self.tainted = true;
                self.clear_authored_files();
                if out.denied_after_spawn {
                    return self.err_with_output(
                        "E_TOOL_DENIED",
                        &format!("Tool '{}' spawned but containment failed", tool),
                        &out.stderr,
                    );
                }
                if out.timed_out {
                    return self.err_json(
                        "E_TOOL_TIMEOUT",
                        &format!("Tool '{}' exceeded the timeout", tool),
                    );
                }
                let output = if out.stderr.is_empty() {
                    out.stdout
                } else if out.stdout.is_empty() {
                    out.stderr
                } else {
                    format!("{}\n{}", out.stdout, out.stderr)
                };
                if out.exit_code == Some(0) {
                    self.ok_json(&output)
                } else {
                    self.err_with_output(
                        "E_TOOL_EXIT",
                        &format!("Tool '{}' exited with {:?}", tool, out.exit_code),
                        &output,
                    )
                }
            }
            Err(d) => self.err_json(&d.code, &d.message),
        }
    }

    pub(crate) fn step_run_ir(&mut self, code: &str) -> String {
        if let Some(err) = self.taint_gate() {
            return err;
        }
        if self.fuel_left < FUEL_RUN_IR {
            return self.err_json("E_FUEL_EXHAUSTED", "Session fuel exhausted");
        }
        self.fuel_left -= FUEL_RUN_IR;
        self.tainted = true;
        self.clear_authored_files();
        let ctx = ToolContext {
            sandbox_root: self.sandbox_root.clone(),
            sandbox_id: self.sandbox_id,
            python: crate::mcp_exec::find_python(),
            default_lib: self.default_lib.clone(),
            exec_tools: self.tools.clone(),
        };
        let target = if self.profile.is_sw_gb() {
            "rust-nostd"
        } else {
            "python"
        };
        let args = obj(vec![
            ("code", s(code)),
            ("target", s(target)),
            ("profile", s(self.profile.as_str())),
        ]);
        match mcp_tools::tool_run(&ctx, &args) {
            Ok(out) if out.is_error => {
                let (code_name, message) = extract_error(&out.structured)
                    .unwrap_or_else(|| ("E_RUN_IR".to_string(), out.text.clone()));
                self.err_json(&code_name, &message)
            }
            Ok(out) => self.ok_json(&mcp_tools::trunc(&out.text, 2000)),
            Err(message) => self.err_json("E_RUN_IR", &message),
        }
    }
}

fn arg_outcome(session: &ShellSession, message: &str) -> ToolOutcome {
    let structured = obj(vec![
        ("ok", b(false)),
        ("status", s("error")),
        ("stage", s("args")),
        (
            "errors",
            arr(vec![obj(vec![
                ("code", s("E_TOOL_ARGS")),
                ("message", s(message)),
                (
                    "hint",
                    s("Fix the tool arguments to match the tool inputSchema."),
                ),
            ])]),
        ),
        ("tainted", b(session.tainted)),
        (
            "fuel_left",
            n(session.fuel_left.min(i64::MAX as u64) as i64),
        ),
    ]);
    ToolOutcome {
        is_error: true,
        text: mcp_json::to_string(&structured),
        structured,
    }
}

/// MCP wrapper for `prism_shell_step(step)` backed by the connection's `ShellSession`.
pub fn tool_shell_step(session: &mut ShellSession, args: &Json) -> Result<ToolOutcome, String> {
    if let Err(message) = mcp_tools::check_keys(args, &["step", "profile"]) {
        return Ok(arg_outcome(session, &message));
    }
    let step = match args.get("step") {
        Some(Json::Str(value)) if !value.trim().is_empty() => value.clone(),
        Some(Json::Str(_)) => {
            return Ok(arg_outcome(
                session,
                "argument 'step' must be a non-empty string",
            ))
        }
        Some(_) => return Ok(arg_outcome(session, "argument 'step' must be a string")),
        None => return Ok(arg_outcome(session, "missing required argument 'step'")),
    };
    let profile_s = match mcp_tools::optional_str(args, "profile", "v09") {
        Ok(value) => value,
        Err(message) => return Ok(arg_outcome(session, &message)),
    };
    let Some(profile) = crate::v10::profile::Profile::parse(&profile_s) else {
        return Ok(arg_outcome(
            session,
            "argument 'profile' must be 'v09', 'v10', or 'sw-gb'",
        ));
    };
    let text = session.step_with_profile(&step, profile);
    let structured = mcp_json::parse(&text)
        .map_err(|_| "internal shell JSON serialization error".to_string())?;
    let is_error = structured.get("status").and_then(Json::as_str) == Some("error");
    Ok(ToolOutcome {
        is_error,
        text,
        structured,
    })
}
