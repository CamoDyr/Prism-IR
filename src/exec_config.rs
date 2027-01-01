//! Parsing and validation for `prism-tools.json` (Safe-by-Default whitelist).

use std::collections::HashMap;

use crate::diagnostics::Diagnostic;
use crate::exec_guard::{ToolConfig, ToolSpec, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT_MS};
use crate::mcp_json::Json;

#[path = "exec_config_validate.rs"]
mod validate;

pub use validate::STOP_LIST;
use validate::{alias_value, reject_unknown_keys};

pub(crate) fn unsafe_cfg(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(
        "E_UNSAFE_TOOL_CONFIG",
        "prism-tools.json",
        1,
        1,
        message,
        "Use a prism-tools.json outside the sandbox with explicit safe binaries, subcommands and flags; shell interpreters and destructive tools are always forbidden.",
    )
}

fn strip_ext(lower: &str) -> &str {
    for ext in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            return stem;
        }
    }
    lower
}

pub fn is_stop_listed(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    STOP_LIST.contains(&strip_ext(&lower))
}

pub(crate) fn bad_token_text(text: &str) -> Option<&'static str> {
    for pat in [";", "&&", "||", "|", "`", "$(", ">", "<", ".."] {
        if text.contains(pat) {
            return Some(pat);
        }
    }
    if text.contains('&') || text.contains('$') || text.contains('\0') {
        return Some("shell metacharacter");
    }
    None
}

pub(crate) fn absolute_arg(arg: &str) -> bool {
    if arg.starts_with('/') || arg.starts_with('\\') {
        return true;
    }
    if let Some(rest) = arg.strip_prefix('~') {
        if rest.starts_with('/') || rest.starts_with('\\') {
            return true;
        }
    }
    let bytes = arg.as_bytes();
    bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic()
}

fn safe_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn json_u64(value: &Json) -> Option<u64> {
    match value {
        Json::Num(raw) => raw.parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_tokens(value: &Json, node: &str) -> Result<Vec<String>, Diagnostic> {
    let mut out = Vec::new();
    match value {
        Json::Str(text) => out.extend(text.split_whitespace().map(String::from)),
        Json::Arr(items) => {
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(unsafe_cfg(format!("{} must contain only strings", node)));
                };
                out.push(text.to_string());
            }
        }
        _ => {
            return Err(unsafe_cfg(format!(
                "{} must be a string or string array",
                node
            )))
        }
    }
    if out.is_empty() {
        return Err(unsafe_cfg(format!("{} must not be empty", node)));
    }
    for token in &out {
        if bad_token_text(token).is_some() || absolute_arg(token) || token.contains(' ') {
            return Err(unsafe_cfg(format!("unsafe token in {}: '{}'", node, token)));
        }
    }
    Ok(out)
}

fn parse_spec(name: &str, obj: &Json) -> Result<ToolSpec, Diagnostic> {
    reject_unknown_keys(
        obj,
        &[
            "name",
            "binary",
            "command",
            "subcommands",
            "allowed_subcommands",
            "flags",
            "allowed_flags",
            "allow_positional",
            "max_args",
        ],
        &format!("tool '{}'", name),
    )?;
    if let Some(name_value) = obj.get("name") {
        if name_value.as_str() != Some(name) {
            return Err(unsafe_cfg(format!(
                "tool '{}' has a mismatched name field",
                name
            )));
        }
    }
    if !safe_identifier(name) {
        return Err(unsafe_cfg(format!("invalid tool name '{}'", name)));
    }
    if is_stop_listed(name) {
        return Err(unsafe_cfg(format!(
            "tool '{}' is always forbidden by the Poka-Yoke stop-list",
            name
        )));
    }
    let binary = alias_value(obj, "binary", "command", &format!("tool '{}'", name))?
        .and_then(Json::as_str)
        .ok_or_else(|| unsafe_cfg(format!("tool '{}' requires a binary field", name)))?
        .trim()
        .to_string();
    if !safe_identifier(&binary) || is_stop_listed(&binary) {
        return Err(unsafe_cfg(format!(
            "tool '{}' binary '{}' is forbidden or not a plain executable name",
            name, binary
        )));
    }
    let sub_value = alias_value(
        obj,
        "subcommands",
        "allowed_subcommands",
        &format!("tool '{}'", name),
    )?;
    let mut subcommands: Vec<Vec<String>> = Vec::new();
    if let Some(value) = sub_value {
        match value {
            Json::Arr(items) => {
                for item in items {
                    subcommands.push(parse_tokens(item, "subcommands")?);
                }
            }
            Json::Str(text) => {
                subcommands.push(parse_tokens(&Json::Str(text.clone()), "subcommands")?)
            }
            _ => {
                return Err(unsafe_cfg(format!(
                    "tool '{}' subcommands must be an array",
                    name
                )))
            }
        }
    }
    let flags_value = alias_value(obj, "flags", "allowed_flags", &format!("tool '{}'", name))?;
    let mut flags: Vec<String> = Vec::new();
    if let Some(value) = flags_value {
        let Json::Arr(items) = value else {
            return Err(unsafe_cfg(format!(
                "tool '{}' flags must be an array",
                name
            )));
        };
        for item in items {
            let Some(flag) = item.as_str() else {
                return Err(unsafe_cfg(format!("tool '{}' flags must be strings", name)));
            };
            if !flag.starts_with('-')
                || !safe_identifier(&flag[1..])
                || bad_token_text(flag).is_some()
            {
                return Err(unsafe_cfg(format!(
                    "unsafe flag '{}' for tool '{}'",
                    flag, name
                )));
            }
            flags.push(flag.to_string());
        }
    }
    let allow_positional = match obj.get("allow_positional") {
        None => false,
        Some(Json::Bool(v)) => *v,
        Some(_) => {
            return Err(unsafe_cfg(format!(
                "tool '{}' allow_positional must be bool",
                name
            )))
        }
    };
    let max_args = match obj.get("max_args") {
        None => 16,
        Some(v) => json_u64(v)
            .filter(|n| *n <= 64)
            .map(|n| n as usize)
            .ok_or_else(|| {
                unsafe_cfg(format!(
                    "tool '{}' max_args must be an integer in 0..=64",
                    name
                ))
            })?,
    };
    Ok(ToolSpec {
        name: name.to_string(),
        binary,
        subcommands,
        flags,
        allow_positional,
        max_args,
    })
}

pub(crate) fn parse_config(text: &str) -> Result<ToolConfig, Diagnostic> {
    let root = crate::mcp_json::parse(text)
        .map_err(|e| unsafe_cfg(format!("invalid prism-tools.json: {}", e)))?;
    let Json::Obj(_) = &root else {
        return Err(unsafe_cfg("prism-tools.json root must be an object"));
    };
    reject_unknown_keys(
        &root,
        &[
            "timeout_ms",
            "max_output_bytes",
            "require_os_sandbox",
            "sandbox_wrapper",
            "tools",
        ],
        "prism-tools.json",
    )?;
    let timeout_ms = match root.get("timeout_ms") {
        None => DEFAULT_TIMEOUT_MS,
        Some(value) => json_u64(value)
            .filter(|v| (10..=60_000).contains(v))
            .ok_or_else(|| unsafe_cfg("timeout_ms must be an integer in 10..=60000"))?,
    };
    let max_output_bytes = match root.get("max_output_bytes") {
        None => DEFAULT_MAX_OUTPUT_BYTES,
        Some(value) => json_u64(value)
            .filter(|v| (16..=DEFAULT_MAX_OUTPUT_BYTES as u64).contains(v))
            .map(|v| v as usize)
            .ok_or_else(|| unsafe_cfg("max_output_bytes must be an integer in 16..=65536"))?,
    };
    let require_os_sandbox = crate::mcp_sandbox::parse_require_os_sandbox(&root)?;
    let sandbox_wrapper = crate::mcp_sandbox::parse_sandbox_wrapper(&root)?;
    let mut tools = HashMap::new();
    if let Some(tools_value) = root.get("tools") {
        match tools_value {
            Json::Obj(items) => {
                for (name, spec) in items {
                    tools.insert(name.clone(), parse_spec(name, spec)?);
                }
            }
            Json::Arr(items) => {
                for spec in items {
                    let Some(name) = spec.get("name").and_then(Json::as_str) else {
                        return Err(unsafe_cfg("each tool array entry requires a name"));
                    };
                    if tools.contains_key(name) {
                        return Err(unsafe_cfg(format!("duplicate tool '{}'", name)));
                    }
                    tools.insert(name.to_string(), parse_spec(name, spec)?);
                }
            }
            _ => return Err(unsafe_cfg("tools must be an object or array")),
        }
    }
    Ok(ToolConfig {
        tools,
        timeout_ms,
        max_output_bytes,
        require_os_sandbox,
        sandbox_wrapper,
    })
}
