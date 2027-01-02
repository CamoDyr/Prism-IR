//! Compact VibeMap hints for MCP error responses.
use crate::diagnostics::Diagnostic;
use crate::mcp_json::{s, Json};

pub const VIBEMAP_HINT: &str =
    "Call prism_inspect_map (VibeMap) to inspect function stack budgets, taint flow, and call graph before patching";

pub fn is_vibemap_code(code: &str) -> bool {
    matches!(
        code,
        "E_STACK_BUDGET"
            | "E_CALL_CYCLE"
            | "E_RECURSION"
            | "E_SESSION_TAINT"
            | "E_UNKNOWN_FN"
            | "E_UNKNOWN_LIB"
            | "E_IMPORT"
            | "E_LIB_IO"
            | "E_CALL_ARITY"
            | "E_CALL_IN_CONTRACT"
    ) || code.starts_with("E_TAINT_")
        || code.starts_with("E_CALL_DEPTH")
}

pub fn attach_code_hint(value: Json, code: &str) -> Json {
    if !is_vibemap_code(code) {
        return value;
    }
    attach_hint(value)
}

pub fn attach_diag_hint(value: Json, diagnostics: &[Diagnostic]) -> Json {
    if diagnostics.iter().any(|d| is_vibemap_code(&d.code)) {
        attach_hint(value)
    } else {
        value
    }
}

fn attach_hint(mut value: Json) -> Json {
    if let Json::Obj(items) = &mut value {
        if !items.iter().any(|(k, _)| k == "hint") {
            items.push(("hint".into(), s(VIBEMAP_HINT)));
        }
    }
    value
}
