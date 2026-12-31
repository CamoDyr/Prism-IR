//! Std-only Prism MCP server (`prism-mcp`): newline-delimited JSON-RPC 2.0 over stdio.

use std::io::{self, BufRead, Write};
use std::process::exit;

use crate::exec_guard;
use crate::mcp_exec;
use crate::mcp_json::{self, arr, b, n, obj, s, Json};
use crate::mcp_schema::tools_schema;
use crate::mcp_tools::{self, ToolContext, ToolOutcome};
use crate::sandbox_guard;
use crate::shell_ops;
use crate::shell_state::ShellSession;

struct RpcError {
    code: i64,
    message: String,
}

fn rpc_err(code: i64, message: impl Into<String>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
    }
}

fn error_response(id: Json, code: i64, message: &str) -> Json {
    obj(vec![
        ("jsonrpc", s("2.0")),
        ("id", id),
        (
            "error",
            obj(vec![("code", n(code)), ("message", s(message))]),
        ),
    ])
}

fn success_response(id: Json, result: Json) -> Json {
    obj(vec![("jsonrpc", s("2.0")), ("id", id), ("result", result)])
}

fn tool_result(outcome: ToolOutcome) -> Json {
    obj(vec![
        (
            "content",
            arr(vec![obj(vec![
                ("type", s("text")),
                ("text", s(&outcome.text)),
            ])]),
        ),
        ("isError", b(outcome.is_error)),
        ("structuredContent", outcome.structured),
    ])
}

fn handle_tools_call(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    params: &Json,
) -> Result<Json, RpcError> {
    let name = match params.get("name").and_then(Json::as_str) {
        Some(n) => n,
        None => return Err(rpc_err(-32602, "Invalid params: missing tool name")),
    };
    let args = match params.get("arguments") {
        None | Some(Json::Null) => obj(vec![]),
        Some(v @ Json::Obj(_)) => v.clone(),
        Some(_) => {
            return Err(rpc_err(
                -32602,
                "Invalid params: arguments must be an object",
            ))
        }
    };
    let outcome = match name {
        "prism_run" => mcp_tools::tool_run(ctx, &args),
        "prism_inspect_map" => crate::mcp_map_tool::tool_inspect_map(ctx, &args),
        "prism_exec_tool" => crate::mcp_exec_tool::tool_exec(ctx, &args),
        "prism_shell_step" => shell_ops::tool_shell_step(shell, &args),
        "prism_undo" => crate::mcp_undo_tool::tool_undo(ctx, &args),
        other => return Err(rpc_err(-32602, format!("Unknown tool '{}'", other))),
    };
    match outcome {
        Ok(out) => Ok(tool_result(out)),
        Err(msg) => Ok(tool_result(mcp_tools::simple_error(
            "args",
            "E_TOOL_ARGS",
            &msg,
            "Fix the tool arguments to match the tool inputSchema.",
        ))),
    }
}

fn dispatch(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    method: &str,
    params: &Json,
) -> Result<Json, RpcError> {
    match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Json::as_str)
                .unwrap_or("2025-06-18");
            Ok(obj(vec![
                ("protocolVersion", s(version)),
                ("capabilities", obj(vec![("tools", obj(vec![]))])),
                (
                    "serverInfo",
                    obj(vec![("name", s("prism-mcp")), ("version", s(crate::PRODUCT_VERSION))]),
                ),
                (
                    "instructions",
                    s("Use prism_run to validate/explain/execute Prism-IR code, prism_inspect_map for v09 dependency/capability/contract/fuel maps, prism_exec_tool for explicitly whitelisted external commands when launched with --tools-config, prism_shell_step for persistent taint-tracked prism shell steps, and prism_undo for sandbox-scoped snapshot rollback."),
                ),
            ]))
        }
        "ping" => Ok(obj(vec![])),
        "tools/list" => Ok(obj(vec![("tools", tools_schema())])),
        "tools/call" => handle_tools_call(ctx, shell, params),
        "notifications/initialized" => Ok(obj(vec![])),
        other => Err(rpc_err(-32601, format!("Method not found: {}", other))),
    }
}

fn handle_line(ctx: &ToolContext, shell: &mut ShellSession, line: &str) -> Option<Json> {
    let msg = match mcp_json::parse(line) {
        Ok(v) => v,
        Err(_) => return Some(error_response(Json::Null, -32700, "Parse error")),
    };
    let Json::Obj(_) = &msg else {
        return Some(error_response(Json::Null, -32600, "Invalid Request"));
    };
    let method = match msg.get("method").and_then(Json::as_str) {
        Some(m) => m,
        None => {
            return Some(error_response(
                msg.get("id").cloned().unwrap_or(Json::Null),
                -32600,
                "Invalid Request",
            ))
        }
    };
    let id_present = msg.get("id").is_some();
    let id = msg.get("id").cloned().unwrap_or(Json::Null);
    let params = msg.get("params").cloned().unwrap_or(Json::Null);
    if method.starts_with("notifications/") && !id_present {
        return None;
    }
    match dispatch(ctx, shell, method, &params) {
        Ok(result) => {
            if id_present {
                Some(success_response(id, result))
            } else {
                None
            }
        }
        Err(e) => {
            if id_present {
                Some(error_response(id, e.code, &e.message))
            } else {
                None
            }
        }
    }
}

pub fn run_cli() -> ! {
    let cli = crate::mcp_cli::parse_cli();
    let allow_model_reset_taint = cli.allow_model_reset_taint;
    let sandbox_root = cli.sandbox_root;
    let default_lib = cli.lib_dir;
    let sandbox_id = match sandbox_guard::capture_sandbox_identity(&sandbox_root) {
        Ok(id) => id,
        Err(d) => {
            eprintln!("prism-mcp: {}: {}", d.code, d.message);
            exit(2);
        }
    };
    let exec_tools = match cli.tools_config {
        None => None,
        Some(path) => match exec_guard::load_config(&path, &sandbox_root) {
            Ok(config) => Some(config),
            Err(d) => {
                eprintln!("prism-mcp: {}: {}", d.code, d.message);
                exit(2);
            }
        },
    };
    let ctx = ToolContext {
        sandbox_root,
        sandbox_id,
        python: mcp_exec::find_python(),
        default_lib,
        exec_tools,
    };
    let mut shell = ShellSession::new(
        ctx.sandbox_root.clone(),
        ctx.sandbox_id,
        true,
        ctx.default_lib.clone(),
        ctx.exec_tools.clone(),
    );
    shell.allow_model_reset_taint = allow_model_reset_taint;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut reader = stdin.lock();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        let read = match reader.read_until(b'\n', &mut buf) {
            Ok(n) => n,
            Err(_) => break,
        };
        if read == 0 {
            break;
        }
        let response = match std::str::from_utf8(&buf) {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                handle_line(&ctx, &mut shell, trimmed)
            }
            Err(_) => Some(error_response(Json::Null, -32700, "Parse error")),
        };
        if let Some(resp) = response {
            let text = mcp_json::to_string(&resp);
            if writeln!(out, "{}", text).is_err() {
                break;
            }
            let _ = out.flush();
        }
    }
    exit(0);
}
