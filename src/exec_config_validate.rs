//! Strict schema helpers for `prism-tools.json`.

use crate::diagnostics::Diagnostic;
use crate::mcp_json::Json;

use super::unsafe_cfg;

pub const STOP_LIST: &[&str] = &[
    "rm",
    "del",
    "rmdir",
    "format",
    "sh",
    "bash",
    "cmd",
    "powershell",
    "pwsh",
    "curl",
    "wget",
];

pub fn reject_unknown_keys(obj: &Json, allowed: &[&str], node: &str) -> Result<(), Diagnostic> {
    let Json::Obj(items) = obj else {
        return Err(unsafe_cfg(format!("{} must be an object", node)));
    };
    for (key, _) in items {
        if !allowed.contains(&key.as_str()) {
            return Err(unsafe_cfg(format!(
                "unknown field '{}' in {}; security config must fail closed",
                key, node
            )));
        }
    }
    Ok(())
}

pub fn alias_value<'a>(
    obj: &'a Json,
    primary: &str,
    alias: &str,
    node: &str,
) -> Result<Option<&'a Json>, Diagnostic> {
    match (obj.get(primary), obj.get(alias)) {
        (Some(_), Some(_)) => Err(unsafe_cfg(format!(
            "{} sets both '{}' and '{}'",
            node, primary, alias
        ))),
        (Some(value), None) | (None, Some(value)) => Ok(Some(value)),
        (None, None) => Ok(None),
    }
}
