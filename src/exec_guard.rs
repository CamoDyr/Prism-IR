//! Declarative Safe-by-Default whitelist and args guard for external CLI tools in `prism-mcp`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diagnostics::Diagnostic;
use crate::exec_config::{absolute_arg, bad_token_text, is_stop_listed, parse_config};
use crate::fs_identity::FileId;

pub use crate::exec_config::STOP_LIST;
pub const DEFAULT_TIMEOUT_MS: u64 = 15_000;
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 65_536;

#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: String,
    pub binary: String,
    pub subcommands: Vec<Vec<String>>,
    pub flags: Vec<String>,
    pub allow_positional: bool,
    pub max_args: usize,
}

#[derive(Clone, Debug)]
pub struct ToolConfig {
    pub tools: HashMap<String, ToolSpec>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub require_os_sandbox: bool,
    pub sandbox_wrapper: Option<Vec<String>>,
}

pub struct ExecOutcome {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub truncated: bool,
    pub timed_out: bool,
    pub spawned: bool,
    pub denied_after_spawn: bool,
}

fn diag(code: &str, node: &str, message: impl Into<String>, hint: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, node, 1, 1, message, hint)
}

/// Load and validate `prism-tools.json` from outside the sandbox.
pub fn load_config(path: &Path, sandbox_root: &Path) -> Result<ToolConfig, Diagnostic> {
    let canon_cfg = fs::canonicalize(path).map_err(|e| {
        diag(
            "E_TOOL_DENIED",
            &path.to_string_lossy(),
            format!("Cannot read tools config '{}': {}", path.display(), e),
            "Pass an existing prism-tools.json outside the sandbox via --tools-config.",
        )
    })?;
    let canon_sandbox =
        fs::canonicalize(sandbox_root).unwrap_or_else(|_| sandbox_root.to_path_buf());
    if canon_cfg.starts_with(&canon_sandbox) {
        return Err(diag(
            "E_PROTECTED_PATH",
            &canon_cfg.to_string_lossy(),
            "prism-tools.json must be stored outside the sandbox directory",
            "Move prism-tools.json outside the sandbox and pass it with --tools-config.",
        ));
    }
    let text = fs::read_to_string(&canon_cfg).map_err(|e| {
        diag(
            "E_TOOL_DENIED",
            &canon_cfg.to_string_lossy(),
            format!("Cannot read tools config: {}", e),
            "Ensure prism-tools.json is a readable UTF-8 JSON file.",
        )
    })?;
    parse_config(&text)
}

pub fn validate_args(spec: &ToolSpec, args: &[String]) -> Result<(), Diagnostic> {
    if args.len() > spec.max_args {
        return Err(diag(
            "E_TOOL_DENIED",
            &spec.name,
            format!(
                "Tool '{}' accepts at most {} arguments (got {})",
                spec.name,
                spec.max_args,
                args.len()
            ),
            "Pass fewer arguments from the explicit whitelist subset.",
        ));
    }
    for arg in args {
        if arg.is_empty() {
            return Err(diag(
                "E_TOOL_DENIED",
                &spec.name,
                "Empty argument is not allowed",
                "Remove empty arguments.",
            ));
        }
        if let Some(pat) = bad_token_text(arg) {
            return Err(diag(
                "E_TOOL_DENIED",
                &spec.name,
                format!(
                    "Argument '{}' contains forbidden shell/dot pattern '{}'",
                    arg, pat
                ),
                "Shell metacharacters (; && || | ` $() > <) and '..' are forbidden; pass one argument per argv item.",
            ));
        }
        if absolute_arg(arg) {
            return Err(diag(
                "E_TOOL_DENIED",
                &spec.name,
                format!("Absolute path argument '{}' is forbidden", arg),
                "Use only sandbox-relative paths, one argv item per argument, with no '..' or shell operators.",
            ));
        }
        if arg.to_ascii_lowercase().contains("prism-tools.json") {
            return Err(diag(
                "E_PROTECTED_PATH",
                &spec.name,
                "Arguments targeting prism-tools.json are forbidden",
                "prism-tools.json is a protected external configuration file.",
            ));
        }
    }
    let mut rest = args;
    if !spec.subcommands.is_empty() {
        let mut matched: Option<&[String]> = None;
        for sub in &spec.subcommands {
            if args.len() >= sub.len()
                && args[..sub.len()] == sub[..]
                && matched.is_none_or(|best| sub.len() > best.len())
            {
                matched = Some(sub.as_slice());
            }
        }
        let Some(sub) = matched else {
            let allowed = spec
                .subcommands
                .iter()
                .map(|s| s.join(" "))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(diag(
                "E_TOOL_DENIED",
                &spec.name,
                format!("Subcommand is not allowed for tool '{}'", spec.name),
                format!("Allowed subcommands for '{}': {}.", spec.name, allowed),
            ));
        };
        rest = &args[sub.len()..];
    }
    for arg in rest {
        if arg.starts_with('-') {
            if !spec.flags.iter().any(|f| f == arg) {
                let allowed = if spec.flags.is_empty() {
                    "(none)".to_string()
                } else {
                    spec.flags.join(", ")
                };
                return Err(diag(
                    "E_TOOL_DENIED",
                    &spec.name,
                    format!("Flag '{}' is not allowed for tool '{}'", arg, spec.name),
                    format!("Allowed flags: {}.", allowed),
                ));
            }
        } else if !spec.allow_positional {
            return Err(diag(
                "E_TOOL_DENIED",
                &spec.name,
                format!(
                    "Positional argument '{}' is not allowed for tool '{}'",
                    arg, spec.name
                ),
                "Use only configured subcommands/flags, or explicitly set allow_positional=true for safe sandbox-relative arguments.",
            ));
        }
    }
    Ok(())
}

fn exec_tool_checked(
    config: &ToolConfig,
    sandbox_root: &Path,
    expected: Option<&FileId>,
    tool: &str,
    args: &[String],
) -> Result<ExecOutcome, Diagnostic> {
    let Some(spec) = config.tools.get(tool) else {
        return Err(diag(
            "E_TOOL_DENIED",
            tool,
            format!("Tool '{}' is not enabled in prism-tools.json", tool),
            "Safe-by-Default: only explicitly whitelisted tools can run; add a safe entry to external prism-tools.json.",
        ));
    };
    validate_args(spec, args)?;
    if let Some(id) = expected {
        crate::sandbox_guard::verify_sandbox_identity(sandbox_root, id)?;
    }
    crate::exec_run::run_tool(config, sandbox_root, spec, args)
}

pub fn exec_tool(
    config: &ToolConfig,
    sandbox_root: &Path,
    tool: &str,
    args: &[String],
) -> Result<ExecOutcome, Diagnostic> {
    exec_tool_checked(config, sandbox_root, None, tool, args)
}

/// Re-verify the sandbox identity immediately before spawning the whitelisted process.
pub fn exec_tool_in_sandbox(
    config: &ToolConfig,
    sandbox_root: &Path,
    expected: &FileId,
    tool: &str,
    args: &[String],
) -> Result<ExecOutcome, Diagnostic> {
    exec_tool_checked(config, sandbox_root, Some(expected), tool, args)
}

pub fn config_path_display(path: &Path) -> String {
    PathBuf::from(path).to_string_lossy().into_owned()
}

pub fn stop_listed(name: &str) -> bool {
    is_stop_listed(name)
}
