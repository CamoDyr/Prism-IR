//! Argument validation for `mcp_policy` tools. Pure/side-effect free: a denial
//! returned here happens before taint/fuel gates and is always free.

use crate::mcp_json::Json;

pub(crate) fn validate_keys(args: &Json, allowed: &[&str]) -> Result<(), String> {
    let Json::Obj(items) = args else {
        return Err("arguments must be a JSON object".into());
    };
    for (key, _) in items {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unknown argument '{}'", key));
        }
    }
    Ok(())
}

fn optional_string(args: &Json, key: &str) -> Result<(), String> {
    match args.get(key) {
        None | Some(Json::Str(_)) => Ok(()),
        Some(_) => Err(format!("argument '{}' must be a string", key)),
    }
}

fn required_string(args: &Json, key: &str) -> Result<(), String> {
    match args.get(key) {
        Some(Json::Str(value)) if !value.trim().is_empty() => Ok(()),
        Some(Json::Str(_)) => Err(format!("argument '{}' must be a non-empty string", key)),
        Some(_) => Err(format!("argument '{}' must be a string", key)),
        None => Err(format!("missing required argument '{}'", key)),
    }
}

pub(crate) fn present(args: &Json, key: &str) -> bool {
    args.get(key)
        .is_some_and(|value| !matches!(value, Json::Null))
}

pub(crate) fn validate_run(args: &Json) -> Result<(), String> {
    validate_keys(args, &["code", "file", "target", "lib_dir", "profile"])?;
    if matches!(args.get("code"), Some(Json::Null)) || matches!(args.get("file"), Some(Json::Null))
    {
        return Err("arguments 'code' and 'file' must be strings".into());
    }
    if present(args, "code") == present(args, "file") {
        return Err("provide exactly one of 'code' or 'file'".into());
    }
    if present(args, "code") {
        required_string(args, "code")?;
    } else {
        required_string(args, "file")?;
    }
    optional_string(args, "target")?;
    optional_string(args, "lib_dir")?;
    optional_string(args, "profile")?;
    let profile = args.get("profile").and_then(Json::as_str).unwrap_or("v09");
    if !matches!(profile, "v09" | "v10" | "sw-gb") {
        return Err("argument 'profile' must be 'v09', 'v10', or 'sw-gb'".into());
    }
    if let Some(target) = args.get("target").and_then(Json::as_str) {
        if !matches!(target, "python" | "rust" | "rust-nostd") {
            return Err("argument 'target' must be 'python', 'rust', or 'rust-nostd'".into());
        }
        if profile == "v09" && target == "rust-nostd" {
            return Err("argument 'target' must be 'python' or 'rust'".into());
        }
        if (profile == "sw-gb" && target == "python")
            || (profile == "v10" && target == "rust-nostd")
        {
            return Err("argument 'target' is incompatible with 'profile'".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_exec(args: &Json) -> Result<(), String> {
    validate_keys(args, &["tool", "args"])?;
    required_string(args, "tool")?;
    match args.get("args") {
        None => Ok(()),
        Some(Json::Arr(items)) if items.iter().all(|item| item.as_str().is_some()) => Ok(()),
        Some(_) => Err("argument 'args' must be an array of strings".into()),
    }
}

pub(crate) fn validate_inspect(args: &Json) -> Result<(), String> {
    validate_keys(args, &["code", "format", "profile"])?;
    required_string(args, "code")?;
    optional_string(args, "format")?;
    optional_string(args, "profile")?;
    if let Some(format) = args.get("format").and_then(Json::as_str) {
        if !matches!(format, "mermaid" | "json" | "html") {
            return Err("argument 'format' must be 'mermaid', 'json', or 'html'".into());
        }
    }
    Ok(())
}
