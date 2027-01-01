//! Connection-scoped taint and fuel policy for MCP tools outside shell steps.
//!
//! Rules (shared by every MCP tool and shell step on the same session):
//! - Argument/taint/fuel denials are free: no work is dispatched, no fuel is
//!   charged and taint is not changed.
//! - Dispatched work charges fuel; a failed validation inside the tool
//!   (`E_TOOL_ARGS`, `E_PROFILE_TARGET`) is refunded and does not taint.
//! - Taint is one-way until a host-owned reset: `read-file`, `exec`, `run-ir`,
//!   external `prism_run` file/lib sources and any spawned process taint.
//! - Inline/authored `prism_run` (inline `code`, or a `file` whose bytes are
//!   exactly a session-authored file) does not taint.
//! - Once tainted, further `prism_run`/`prism_exec_tool`/`prism_undo` and shell
//!   write/append/exec/run-ir/undo-session are denied with `E_SESSION_TAINT`.

use crate::mcp_json::{b, n, Json};
use crate::mcp_policy_args::{validate_exec, validate_inspect, validate_run};
use crate::mcp_tools::{self, ToolContext, ToolOutcome};
use crate::shell_exec::{FUEL_READ, FUEL_WRITE};
use crate::shell_ops::{FUEL_EXEC, FUEL_RUN_IR};
use crate::shell_state::ShellSession;

fn path_variants(root: &std::path::Path) -> Vec<String> {
    let raw = root.to_string_lossy().into_owned();
    let mut vars = vec![raw.clone()];
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        vars.push(stripped.to_string());
    }
    let canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let craw = canon.to_string_lossy().into_owned();
    vars.push(craw.clone());
    if let Some(stripped) = craw.strip_prefix(r"\\?\") {
        vars.push(stripped.to_string());
    }
    vars.push(raw.replace('\\', "/"));
    vars.retain(|v| v.len() > 3);
    vars.sort_by_key(|v| std::cmp::Reverse(v.len()));
    vars.dedup();
    vars
}

fn redact_text(text: &str, vars: &[String]) -> String {
    let mut out = text.to_string();
    for v in vars {
        out = out.replace(v, "<sandbox>");
        let escaped = v.replace('\\', "\\\\");
        if escaped != *v {
            out = out.replace(&escaped, "<sandbox>");
        }
    }
    out
}

fn redact_json(value: &mut Json, vars: &[String]) {
    match value {
        Json::Str(s) => *s = redact_text(s, vars),
        Json::Arr(items) => items.iter_mut().for_each(|v| redact_json(v, vars)),
        Json::Obj(items) => {
            for (_, v) in items {
                redact_json(v, vars);
            }
        }
        _ => {}
    }
}

pub fn annotate(shell: &ShellSession, mut outcome: ToolOutcome) -> ToolOutcome {
    let vars = path_variants(&shell.sandbox_root);
    redact_json(&mut outcome.structured, &vars);
    outcome.text = redact_text(&outcome.text, &vars);
    let text_is_structured =
        crate::mcp_json::parse(&outcome.text).ok().as_ref() == Some(&outcome.structured);
    if let Json::Obj(items) = &mut outcome.structured {
        items.retain(|(key, _)| key != "tainted" && key != "fuel_left");
        items.push(("tainted".to_string(), b(shell.tainted)));
        items.push((
            "fuel_left".to_string(),
            n(shell.fuel_left.min(i64::MAX as u64) as i64),
        ));
    }
    if text_is_structured {
        outcome.text = crate::mcp_json::to_string(&outcome.structured);
    }
    outcome
}

fn policy_error(
    shell: &ShellSession,
    stage: &str,
    code: &str,
    message: &str,
    hint: &str,
) -> ToolOutcome {
    annotate(shell, mcp_tools::simple_error(stage, code, message, hint))
}

fn arg_error(shell: &ShellSession, message: &str) -> ToolOutcome {
    policy_error(
        shell,
        "args",
        "E_TOOL_ARGS",
        message,
        "Fix the tool arguments to match the tool inputSchema.",
    )
}

fn taint_gate(shell: &ShellSession, stage: &str) -> Option<ToolOutcome> {
    if shell.strict_taint && shell.tainted {
        Some(policy_error(
            shell,
            stage,
            "E_SESSION_TAINT",
            "Session is tainted; reset session taint through the host boundary before retrying",
            "Call host-only (step (reset-taint)) before run/exec/undo.",
        ))
    } else {
        None
    }
}

fn fuel_gate(shell: &ShellSession, stage: &str, cost: u64) -> Option<ToolOutcome> {
    if shell.fuel_left < cost {
        Some(policy_error(
            shell,
            stage,
            "E_FUEL_EXHAUSTED",
            "Session fuel exhausted",
            "Start a new session or use smaller steps.",
        ))
    } else {
        None
    }
}

fn outcome_code(outcome: &ToolOutcome) -> &str {
    outcome
        .structured
        .get("errors")
        .and_then(Json::as_arr)
        .and_then(|errors| errors.first())
        .and_then(|error| error.get("code"))
        .and_then(Json::as_str)
        .unwrap_or("")
}

fn outcome_stage(outcome: &ToolOutcome) -> &str {
    outcome
        .structured
        .get("stage")
        .and_then(Json::as_str)
        .unwrap_or("")
}

pub fn tool_run(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    args: &Json,
) -> Result<ToolOutcome, String> {
    if let Err(message) = validate_run(args) {
        return Ok(arg_error(shell, &message));
    }
    if let Some(outcome) = taint_gate(shell, "run") {
        return Ok(outcome);
    }
    if let Some(outcome) = fuel_gate(shell, "run", FUEL_RUN_IR) {
        return Ok(outcome);
    }
    let authored = args
        .get("file")
        .and_then(Json::as_str)
        .map(|file| shell.is_authored_file(file))
        .unwrap_or(false);
    let external_source = crate::mcp_policy_args::present(args, "file") && !authored;
    let explicit_lib = args
        .get("lib_dir")
        .and_then(Json::as_str)
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    let outcome = mcp_tools::tool_run(ctx, args)?;
    let code = outcome_code(&outcome).to_string();
    let spawned = outcome
        .structured
        .get("spawned")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    if code != "E_TOOL_ARGS" && code != "E_PROFILE_TARGET" {
        shell.fuel_left -= FUEL_RUN_IR;
        if spawned
            || (explicit_lib && code != "E_LIB_IO")
            || (external_source && code != "E_SANDBOX")
        {
            shell.tainted = true;
            shell.clear_authored_files();
        }
    }
    Ok(annotate(shell, outcome))
}

pub fn tool_exec(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    args: &Json,
) -> Result<ToolOutcome, String> {
    if let Err(message) = validate_exec(args) {
        return Ok(arg_error(shell, &message));
    }
    if let Some(outcome) = taint_gate(shell, "exec") {
        return Ok(outcome);
    }
    if let Some(outcome) = fuel_gate(shell, "exec", FUEL_EXEC) {
        return Ok(outcome);
    }
    let outcome = crate::mcp_exec_tool::tool_exec(ctx, args)?;
    let spawned = outcome_stage(&outcome) == "done"
        || outcome_code(&outcome) == "E_TOOL_TIMEOUT"
        || outcome
            .structured
            .get("spawned")
            .and_then(Json::as_bool)
            .unwrap_or(false);
    if spawned {
        shell.fuel_left -= FUEL_EXEC;
        shell.tainted = true;
        shell.clear_authored_files();
    }
    Ok(annotate(shell, outcome))
}

pub fn tool_undo(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    args: &Json,
) -> Result<ToolOutcome, String> {
    if let Err(message) = crate::mcp_policy_args::validate_keys(args, &[]) {
        return Ok(arg_error(shell, &message));
    }
    if let Some(outcome) = taint_gate(shell, "undo") {
        return Ok(outcome);
    }
    if let Some(outcome) = fuel_gate(shell, "undo", FUEL_WRITE) {
        return Ok(outcome);
    }
    let outcome = crate::mcp_undo_tool::tool_undo(ctx, args)?;
    shell.fuel_left -= FUEL_WRITE;
    if !outcome.is_error {
        shell.clear_authored_files();
    }
    Ok(annotate(shell, outcome))
}

pub fn tool_inspect_map(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    args: &Json,
) -> Result<ToolOutcome, String> {
    if let Err(message) = validate_inspect(args) {
        return Ok(arg_error(shell, &message));
    }
    if let Some(outcome) = taint_gate(shell, "map") {
        return Ok(outcome);
    }
    if let Some(outcome) = fuel_gate(shell, "map", FUEL_READ) {
        return Ok(outcome);
    }
    let outcome = crate::mcp_map_tool::tool_inspect_map(ctx, args)?;
    let code = outcome_code(&outcome);
    if code != "E_PROFILE_TARGET" && code != "E_TOOL_ARGS" {
        shell.fuel_left -= FUEL_READ;
    }
    Ok(annotate(shell, outcome))
}
