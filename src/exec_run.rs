//! Direct process execution for the whitelisted `prism_exec_tool` MCP tool.

use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::diagnostics::Diagnostic;
use crate::exec_guard::{ExecOutcome, ToolConfig, ToolSpec};
use crate::process_guard::{spawn_reader, ProcessTree};

pub(crate) fn run_tool(
    config: &ToolConfig,
    sandbox_root: &Path,
    spec: &ToolSpec,
    args: &[String],
) -> Result<ExecOutcome, Diagnostic> {
    let start = Instant::now();
    let (program, full_args) = crate::mcp_sandbox::apply_sandbox_command(
        config.require_os_sandbox,
        config.sandbox_wrapper.as_deref(),
        sandbox_root,
        spec,
        args,
    )?;
    let mut cmd = Command::new(&program);
    cmd.args(&full_args)
        .current_dir(sandbox_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::mcp_exec::apply_safe_env(&mut cmd);
    let mut tree = ProcessTree::configure(&mut cmd).map_err(|e| {
        Diagnostic::new(
            "E_TOOL_DENIED",
            &spec.name,
            1,
            1,
            format!(
                "Failed to contain tool '{}' process tree: {}",
                spec.binary, e
            ),
            "Ensure the platform process-tree containment facility is available.",
        )
    })?;
    let mut child = cmd.spawn().map_err(|e| {
        Diagnostic::new(
            "E_TOOL_DENIED",
            &spec.name,
            1,
            1,
            format!("Failed to start sandboxed tool '{}': {}", spec.binary, e),
            "Ensure the tool (or sandbox wrapper) is installed and available on the sanitized PATH.",
        )
    })?;
    if let Err(e) = tree.attach(&child) {
        tree.terminate(&mut child);
        return Ok(ExecOutcome {
            exit_code: None,
            stdout: String::new(),
            stderr: format!(
                "Failed to contain tool '{}' process tree after spawn: {}",
                spec.binary, e
            ),
            duration_ms: start.elapsed().as_millis() as u64,
            truncated: true,
            timed_out: false,
            spawned: true,
            denied_after_spawn: true,
        });
    }
    let stdout = child.stdout.take().expect("stdout pipe");
    let stderr = child.stderr.take().expect("stderr pipe");
    let cap = config.max_output_bytes;
    let out_rx = spawn_reader(stdout, cap);
    let err_rx = spawn_reader(stderr, cap);
    let deadline = start + Duration::from_millis(config.timeout_ms);
    let mut timed_out = false;
    let mut grace_deadline = None;
    let mut status = None;
    let mut tree_done = false;
    let mut out_result = None;
    let mut err_result = None;
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(done)) => status = Some(done),
                Ok(None) => {}
                Err(_) => {
                    if !timed_out {
                        timed_out = true;
                        tree.terminate(&mut child);
                        tree_done = true;
                        grace_deadline = Some(Instant::now() + Duration::from_millis(500));
                    }
                }
            }
        }
        if status.is_some() && !tree_done {
            // Normal completion still kills remaining descendants so a daemon
            // or pipe holder cannot survive the call.
            tree.terminate(&mut child);
            tree_done = true;
        }
        if out_result.is_none() {
            if let Ok(value) = out_rx.try_recv() {
                out_result = Some(value);
            }
        }
        if err_result.is_none() {
            if let Ok(value) = err_rx.try_recv() {
                err_result = Some(value);
            }
        }
        if status.is_some() && out_result.is_some() && err_result.is_some() {
            break;
        }
        let now = Instant::now();
        if !timed_out && now >= deadline {
            timed_out = true;
            tree.terminate(&mut child);
            tree_done = true;
            if status.is_none() {
                status = child.try_wait().ok().flatten();
            }
            grace_deadline = Some(now + Duration::from_millis(500));
            continue;
        }
        if timed_out && grace_deadline.is_some_and(|grace| now >= grace) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let (out_bytes, out_truncated) = out_result.unwrap_or_else(|| (Vec::new(), true));
    let (err_bytes, err_truncated) = err_result.unwrap_or_else(|| (Vec::new(), true));
    Ok(ExecOutcome {
        exit_code: if timed_out {
            None
        } else {
            status.and_then(|s| s.code())
        },
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
        duration_ms: start.elapsed().as_millis() as u64,
        truncated: out_truncated || err_truncated || timed_out,
        timed_out,
        spawned: true,
        denied_after_spawn: false,
    })
}
