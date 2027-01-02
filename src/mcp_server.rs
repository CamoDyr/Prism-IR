//! Std-only Prism MCP server (`prism-mcp`): newline-delimited JSON-RPC 2.0 over stdio.

use std::io::{self, BufRead, Write};
use std::process::exit;

use crate::exec_guard;
use crate::mcp_exec;
use crate::mcp_json::{arr, b, obj, s, Json};
use crate::mcp_policy;
use crate::mcp_rpc::{
    self, error_response, rpc_err, success_response, Envelope, Lifecycle, Request,
};
use crate::mcp_schema::tools_schema;
use crate::mcp_tools::{self, ToolContext, ToolOutcome};
use crate::sandbox_guard;
use crate::shell_ops;
use crate::shell_state::ShellSession;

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
) -> Result<Json, mcp_rpc::RpcError> {
    let name = match params.get("name").and_then(Json::as_str) {
        Some(n) => n,
        None => return Err(rpc_err(-32602, "Invalid params: missing tool name")),
    };
    let args = match params.get("arguments") {
        None => obj(vec![]),
        Some(v @ Json::Obj(_)) => v.clone(),
        Some(_) => {
            return Err(rpc_err(
                -32602,
                "Invalid params: arguments must be an object",
            ))
        }
    };
    let outcome = match name {
        "prism_run" => mcp_policy::tool_run(ctx, shell, &args),
        "prism_inspect_map" => mcp_policy::tool_inspect_map(ctx, shell, &args),
        "prism_exec_tool" => mcp_policy::tool_exec(ctx, shell, &args),
        "prism_shell_step" => shell_ops::tool_shell_step(shell, &args),
        "prism_undo" => mcp_policy::tool_undo(ctx, shell, &args),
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

fn handle_initialize(params: &Json, state: &mut Lifecycle) -> Result<Json, mcp_rpc::RpcError> {
    if *state != Lifecycle::Uninitialized {
        return Err(rpc_err(-32600, "Invalid Request: duplicate initialize"));
    }
    if ["capabilities", "clientInfo"]
        .iter()
        .any(|key| matches!(params.get(key), Some(v) if !matches!(v, Json::Obj(_))))
    {
        return Err(rpc_err(
            -32602,
            "Invalid params: capabilities/clientInfo must be objects",
        ));
    }
    // Explicit negotiation: echo a supported client version, reject others.
    let version = match params.get("protocolVersion") {
        Some(Json::Str(value)) if mcp_rpc::SUPPORTED_VERSIONS.contains(&value.as_str()) => {
            value.clone()
        }
        _ => {
            return Err(rpc_err(
                -32602,
                "Invalid params: missing or unsupported protocolVersion",
            ))
        }
    };
    *state = Lifecycle::Initializing;
    Ok(obj(vec![
        ("protocolVersion", s(&version)),
        ("capabilities", obj(vec![("tools", obj(vec![]))])),
        (
            "serverInfo",
            obj(vec![
                ("name", s("prism-mcp")),
                ("version", s(crate::PRODUCT_VERSION)),
            ]),
        ),
        (
            "instructions",
            s("Use prism_run to validate/explain/execute Prism-IR code, prism_inspect_map (VibeMap) before editing multi-function modules and whenever diagnostics report E_STACK_BUDGET, E_TAINT_*, E_CALL_DEPTH/call-cycle, or stdlib import/link errors: it returns a compact map of functions, signatures, caps, taint, stack budget and call graph to save context before patching. Use prism_exec_tool only for explicitly whitelisted external commands with --tools-config, prism_shell_step for persistent taint-tracked shell steps, and prism_undo for sandbox-scoped snapshot rollback."),
        ),
    ]))
}

fn dispatch(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    state: &mut Lifecycle,
    req: &Request,
) -> Result<Json, mcp_rpc::RpcError> {
    if req.method == "initialize" {
        return handle_initialize(&req.params, state);
    }
    // MCP allows ping at any lifecycle stage; every other request waits for initialize.
    if req.method == "ping" {
        return Ok(obj(vec![]));
    }
    if *state == Lifecycle::Uninitialized {
        return Err(rpc_err(-32002, "Server not initialized"));
    }
    if req.method == "tools/call" && *state == Lifecycle::Initializing {
        return Err(rpc_err(
            -32002,
            "Server not initialized: send notifications/initialized first",
        ));
    }
    match req.method.as_str() {
        "tools/list" => Ok(obj(vec![("tools", tools_schema())])),
        "tools/call" => handle_tools_call(ctx, shell, &req.params),
        other => Err(rpc_err(-32601, format!("Method not found: {}", other))),
    }
}

fn handle_line(
    ctx: &ToolContext,
    shell: &mut ShellSession,
    state: &mut Lifecycle,
    line: &str,
) -> Option<Json> {
    let req = match mcp_rpc::parse_envelope(line, state) {
        Ok(Envelope::Call(req)) => req,
        Ok(Envelope::Notify(resp)) => return resp,
        Err(resp) => return resp,
    };
    match dispatch(ctx, shell, state, &req) {
        Ok(result) => Some(success_response(req.id, result)),
        Err(e) => Some(error_response(req.id, e.code, &e.message)),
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
    let mut initialized = Lifecycle::Uninitialized;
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
                handle_line(&ctx, &mut shell, &mut initialized, trimmed)
            }
            Err(_) => Some(error_response(Json::Null, -32700, "Parse error")),
        };
        if let Some(resp) = response {
            let text = crate::mcp_json::to_string(&resp);
            if writeln!(out, "{}", text).is_err() {
                break;
            }
            let _ = out.flush();
        }
    }
    exit(0);
}
