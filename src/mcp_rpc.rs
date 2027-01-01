//! JSON-RPC 2.0 envelope parsing and lifecycle state for `prism-mcp`.
//!
//! Lifecycle: `Uninitialized` -> (initialize) -> `Initializing` -> (client
//! sends `notifications/initialized`) -> `Ready`. Duplicate `initialize`,
//! requests before `initialize`, `tools/call` before `notifications/initialized`,
//! invalid `jsonrpc`, non-scalar/null/float `id`, non-object `params`, missing
//! or unsupported `protocolVersion` and `id` on notifications are rejected.

use crate::mcp_json::{self, s, Json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
    Uninitialized,
    Initializing,
    Ready,
}

pub struct RpcError {
    pub code: i64,
    pub message: String,
}

pub fn rpc_err(code: i64, message: impl Into<String>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
    }
}

pub fn error_response(id: Json, code: i64, message: &str) -> Json {
    crate::mcp_json::obj(vec![
        ("jsonrpc", s("2.0")),
        ("id", id),
        (
            "error",
            crate::mcp_json::obj(vec![
                ("code", crate::mcp_json::n(code)),
                ("message", s(message)),
            ]),
        ),
    ])
}

pub fn success_response(id: Json, result: Json) -> Json {
    crate::mcp_json::obj(vec![("jsonrpc", s("2.0")), ("id", id), ("result", result)])
}

pub const SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub struct Request {
    pub id: Json,
    pub method: String,
    pub params: Json,
}

pub enum Envelope {
    /// A notification or a response-free message; one optional error response.
    Notify(Option<Json>),
    Call(Request),
}

/// Validate the JSON-RPC envelope; returns an error response directly when the
/// message must not reach dispatch.
pub fn parse_envelope(line: &str, state: &mut Lifecycle) -> Result<Envelope, Option<Json>> {
    let msg = match mcp_json::parse(line) {
        Ok(v) => v,
        Err(_) => return Err(Some(error_response(Json::Null, -32700, "Parse error"))),
    };
    if !matches!(msg, Json::Obj(_)) {
        return Err(Some(error_response(Json::Null, -32600, "Invalid Request")));
    }
    let id_present = msg.get("id").is_some();
    let id = msg.get("id").cloned().unwrap_or(Json::Null);
    let id_valid = matches!(id, Json::Str(_))
        || matches!(&id, Json::Num(raw) if !raw.contains(['.', 'e', 'E']));
    let response_id = if id_valid { id.clone() } else { Json::Null };
    if msg.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        return Err(Some(error_response(
            response_id,
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
        )));
    }
    let Some(method) = msg.get("method").and_then(Json::as_str) else {
        return Err(Some(error_response(
            response_id,
            -32600,
            "Invalid Request: method must be a string",
        )));
    };
    let params_valid = matches!(msg.get("params"), None | Some(Json::Obj(_)));
    if method.starts_with("notifications/") {
        if id_present {
            return Err(Some(error_response(
                response_id,
                -32600,
                "Invalid Request: notifications must not carry an id",
            )));
        }
        if method == "notifications/initialized"
            && params_valid
            && *state == Lifecycle::Initializing
        {
            *state = Lifecycle::Ready;
        }
        return Ok(Envelope::Notify(None));
    }
    if !id_present || !id_valid {
        return Err(Some(error_response(
            Json::Null,
            -32600,
            "Invalid Request: id must be a string or integer",
        )));
    }
    if !params_valid {
        return Err(Some(error_response(
            id,
            -32602,
            "Invalid params: params must be an object",
        )));
    }
    let params = msg
        .get("params")
        .cloned()
        .unwrap_or_else(|| mcp_json::obj(vec![]));
    Ok(Envelope::Call(Request {
        id,
        method: method.to_string(),
        params,
    }))
}
