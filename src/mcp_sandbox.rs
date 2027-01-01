//! OS-level sandbox policy for `prism_exec_tool` (RT13): config parsing and wrapper routing.
//!
//! `require_os_sandbox` defaults to `true`. On Unix a missing wrapper auto-selects `bwrap`
//! from `PATH`; on Windows an explicit `sandbox_wrapper` is mandatory unless the admin
//! explicitly opts out with `"require_os_sandbox": false`.

#[cfg(unix)]
use std::env;
use std::path::Path;

use crate::diagnostics::Diagnostic;
use crate::exec_guard::ToolSpec;
use crate::mcp_json::Json;

pub const DEFAULT_REQUIRE_OS_SANDBOX: bool = true;

fn cfg_diag(message: impl Into<String>, hint: impl Into<String>) -> Diagnostic {
    Diagnostic::new(
        "E_UNSAFE_TOOL_CONFIG",
        "prism-tools.json",
        1,
        1,
        message,
        hint,
    )
}

pub(crate) fn parse_require_os_sandbox(root: &Json) -> Result<bool, Diagnostic> {
    match root.get("require_os_sandbox") {
        None => Ok(DEFAULT_REQUIRE_OS_SANDBOX),
        Some(Json::Bool(value)) => Ok(*value),
        Some(_) => Err(cfg_diag(
            "require_os_sandbox must be a boolean",
            "Set \"require_os_sandbox\": true (default) or explicitly false after accepting the RT13 risk.",
        )),
    }
}

pub(crate) fn parse_sandbox_wrapper(root: &Json) -> Result<Option<Vec<String>>, Diagnostic> {
    match root.get("sandbox_wrapper") {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Arr(items)) => {
            if items.is_empty() || items.len() > 64 {
                return Err(cfg_diag(
                    "sandbox_wrapper must be a non-empty array (max 64 tokens)",
                    "Provide the wrapper command as an argv array, e.g. [\"bwrap\", \"--unshare-all\", \"--die-with-parent\"].",
                ));
            }
            let mut wrapper = Vec::with_capacity(items.len());
            for item in items {
                let Some(token) = item.as_str() else {
                    return Err(cfg_diag(
                        "sandbox_wrapper must contain only strings",
                        "Provide the wrapper command as an argv array of non-empty strings.",
                    ));
                };
                if token.is_empty()
                    || token.len() > 1024
                    || token.contains('\0')
                    || token.contains('\n')
                    || token.contains('\r')
                {
                    return Err(cfg_diag(
                        "sandbox_wrapper contains an empty or invalid token",
                        "Every sandbox_wrapper token must be a non-empty single-line string.",
                    ));
                }
                wrapper.push(token.to_string());
            }
            Ok(Some(wrapper))
        }
        Some(_) => Err(cfg_diag(
            "sandbox_wrapper must be an array of strings",
            "Provide the wrapper command as an argv array, e.g. [\"bwrap\", \"--unshare-all\"].",
        )),
    }
}

#[cfg(unix)]
fn find_in_path(name: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

#[cfg(unix)]
fn unix_bwrap_command(
    sandbox_root: &Path,
    spec: &ToolSpec,
    args: &[String],
) -> Result<(String, Vec<String>), Diagnostic> {
    let Some(bwrap) = find_in_path("bwrap") else {
        return Err(cfg_diag(
            "OS sandbox required but bwrap was not found in PATH and sandbox_wrapper is not set",
            "Install bubblewrap (bwrap), add \"sandbox_wrapper\" to prism-tools.json, or explicitly set \"require_os_sandbox\": false after accepting the RT13 risk.",
        ));
    };
    let sb = sandbox_root.to_string_lossy().into_owned();
    // No `--new-session` here on purpose: it would put bwrap (and the tool) into a
    // new session, outside the process group that `process_guard_unix` kills, which
    // would break the containment guarantee. `--die-with-parent` (PR_SET_PDEATHSIG)
    // covers an orphaned wrapper instead.
    let mut full_args: Vec<String> = [
        "--unshare-all",
        "--die-with-parent",
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind",
        "/lib",
        "/lib",
        "--ro-bind",
        "/lib64",
        "/lib64",
        "--ro-bind",
        "/bin",
        "/bin",
        "--tmpfs",
        "/tmp",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--bind",
        &sb,
        &sb,
        "--chdir",
        &sb,
        "--",
        &spec.binary,
    ]
    .into_iter()
    .map(String::from)
    .collect();
    full_args.extend(args.iter().cloned());
    Ok((bwrap, full_args))
}

#[cfg(windows)]
fn windows_missing_wrapper() -> Result<(String, Vec<String>), Diagnostic> {
    Err(cfg_diag(
        "OS sandbox required for prism_exec_tool on Windows, but sandbox_wrapper is not configured",
        "Add \"sandbox_wrapper\" (for example a Windows Sandbox/Job Object wrapper) to prism-tools.json, or explicitly set \"require_os_sandbox\": false after accepting the documented RT13 risk.",
    ))
}

/// Resolve the final program + argv after applying `sandbox_wrapper` or the default OS policy.
pub(crate) fn apply_sandbox_command(
    require_os_sandbox: bool,
    sandbox_wrapper: Option<&[String]>,
    sandbox_root: &Path,
    spec: &ToolSpec,
    args: &[String],
) -> Result<(String, Vec<String>), Diagnostic> {
    if let Some(wrapper) = sandbox_wrapper {
        let mut full_args: Vec<String> = if wrapper.len() > 1 {
            wrapper[1..].to_vec()
        } else {
            Vec::new()
        };
        full_args.push(spec.binary.clone());
        full_args.extend(args.iter().cloned());
        return Ok((wrapper[0].clone(), full_args));
    }
    if !require_os_sandbox {
        return Ok((spec.binary.clone(), args.to_vec()));
    }
    #[cfg(unix)]
    {
        unix_bwrap_command(sandbox_root, spec, args)
    }
    #[cfg(windows)]
    {
        let _ = (sandbox_root, spec, args);
        windows_missing_wrapper()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (sandbox_root, spec, args);
        Err(cfg_diag(
            "OS sandbox is required but no sandbox_wrapper is configured for this platform",
            "Add \"sandbox_wrapper\" to prism-tools.json or explicitly set \"require_os_sandbox\": false.",
        ))
    }
}
