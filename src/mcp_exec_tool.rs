//! MCP wrapper for `prism_exec_tool`: whitelisted external commands with Poka-Yoke guards.

use crate::diagnostics::Diagnostic;
use crate::exec_guard;
use crate::mcp_json::{self, arr, b, n, obj, s, Json};
use crate::mcp_tools::{check_keys, error_outcome, trunc, ToolContext, ToolOutcome};

fn diag_obj(code: &str, node: &str, message: &str, hint: &str) -> Json {
    obj(vec![
        ("code", s(code)),
        ("node", s(node)),
        ("line", n(1)),
        ("col", n(1)),
        ("message", s(&trunc(message, 900))),
        ("hint", s(&trunc(hint, 600))),
    ])
}

fn denied(tool: &str, d: &Diagnostic, spawned: bool) -> ToolOutcome {
    let structured = obj(vec![
        ("ok", b(false)),
        ("status", s("error")),
        ("stage", s("exec")),
        ("tool", s(tool)),
        ("spawned", b(spawned)),
        ("exit_code", Json::Null),
        ("stdout", s("")),
        ("stderr", s("")),
        ("duration_ms", n(0)),
        ("truncated", b(false)),
        (
            "errors",
            arr(vec![diag_obj(&d.code, &d.node, &d.message, &d.hint)]),
        ),
        ("hint", s(&trunc(&d.hint, 600))),
    ]);
    ToolOutcome {
        is_error: true,
        text: mcp_json::to_string(&structured),
        structured,
    }
}

fn timeout_outcome(tool: &str, timeout_ms: u64, out: &exec_guard::ExecOutcome) -> ToolOutcome {
    let msg = format!(
        "Tool '{}' exceeded the hard timeout of {} ms",
        tool, timeout_ms
    );
    let hint = "Use a bounded command or raise timeout_ms explicitly in prism-tools.json (hard cap 60000 ms).";
    let structured = obj(vec![
        ("ok", b(false)),
        ("status", s("error")),
        ("stage", s("exec")),
        ("tool", s(tool)),
        ("spawned", b(true)),
        ("exit_code", Json::Null),
        ("stdout", s(&out.stdout)),
        ("stderr", s(&out.stderr)),
        ("duration_ms", n(out.duration_ms as i64)),
        ("truncated", b(out.truncated)),
        (
            "errors",
            arr(vec![diag_obj("E_TOOL_TIMEOUT", "exec", &msg, hint)]),
        ),
        ("hint", s(hint)),
    ]);
    ToolOutcome {
        is_error: true,
        text: mcp_json::to_string(&structured),
        structured,
    }
}

fn parse_tool_args(args: &Json) -> Result<(String, Vec<String>), String> {
    check_keys(args, &["tool", "args"])?;
    let tool = match args.get("tool") {
        Some(Json::Str(value)) if !value.trim().is_empty() => value.clone(),
        Some(Json::Str(_)) => return Err("argument 'tool' must be a non-empty string".into()),
        Some(_) => return Err("argument 'tool' must be a string".into()),
        None => return Err("missing required argument 'tool'".into()),
    };
    let values = match args.get("args") {
        None => Vec::new(),
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err("argument 'args' must be an array of strings".into());
                };
                out.push(text.to_string());
            }
            out
        }
        Some(_) => return Err("argument 'args' must be an array of strings".into()),
    };
    Ok((tool, values))
}

pub fn tool_exec(ctx: &ToolContext, args: &Json) -> Result<ToolOutcome, String> {
    if let Err(d) = ctx.verify_sandbox() {
        return Ok(error_outcome("sandbox", &[d]));
    }
    let (tool, tool_args) = parse_tool_args(args)?;
    let Some(config) = ctx.exec_tools.as_ref() else {
        let d = Diagnostic::new(
            "E_TOOL_DENIED",
            "exec",
            1,
            1,
            format!("External tool '{}' is disabled (Safe-by-Default)", tool),
            "Pass --tools-config <path-to-prism-tools.json outside sandbox> when launching prism-mcp to enable an explicit safe whitelist.",
        );
        return Ok(denied(&tool, &d, false));
    };
    match exec_guard::exec_tool_in_sandbox(
        config,
        &ctx.sandbox_root,
        &ctx.sandbox_id,
        &tool,
        &tool_args,
    ) {
        Ok(out) if out.timed_out => Ok(timeout_outcome(&tool, config.timeout_ms, &out)),
        Ok(out) if out.denied_after_spawn => {
            let d = Diagnostic::new(
                "E_TOOL_DENIED",
                &tool,
                1,
                1,
                out.stderr.clone(),
                "Ensure the platform process-tree containment facility is available.",
            );
            Ok(denied(&tool, &d, true))
        }
        Ok(out) => {
            let exit_code = out.exit_code;
            let ok = exit_code == Some(0);
            let structured = obj(vec![
                ("ok", b(ok)),
                ("status", s(if ok { "ok" } else { "exit" })),
                ("stage", s("done")),
                ("tool", s(&tool)),
                ("spawned", b(true)),
                (
                    "exit_code",
                    exit_code.map(|c| n(c as i64)).unwrap_or(Json::Null),
                ),
                ("stdout", s(&out.stdout)),
                ("stderr", s(&out.stderr)),
                ("duration_ms", n(out.duration_ms as i64)),
                ("truncated", b(out.truncated)),
            ]);
            Ok(ToolOutcome {
                is_error: !ok,
                text: mcp_json::to_string(&structured),
                structured,
            })
        }
        Err(d) => Ok(denied(&tool, &d, false)),
    }
}
