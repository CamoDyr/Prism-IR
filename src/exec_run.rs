//! Direct process execution for the whitelisted `prism_exec_tool` MCP tool.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::diagnostics::Diagnostic;
use crate::exec_guard::{ExecOutcome, ToolConfig, ToolSpec};

fn read_capped<R: Read + Send + 'static>(mut reader: R, cap: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out.len() < cap {
                    let take = n.min(cap - out.len());
                    out.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
        }
    }
    (out, truncated)
}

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
    let stdout = child.stdout.take().expect("stdout pipe");
    let stderr = child.stderr.take().expect("stderr pipe");
    let cap = config.max_output_bytes;
    let out_thread = thread::spawn(move || read_capped(stdout, cap));
    let err_thread = thread::spawn(move || read_capped(stderr, cap));
    let deadline = start + Duration::from_millis(config.timeout_ms);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                break None;
            }
        }
    };
    let (out_bytes, out_truncated) = out_thread.join().unwrap_or_else(|_| (Vec::new(), true));
    let (err_bytes, err_truncated) = err_thread.join().unwrap_or_else(|_| (Vec::new(), true));
    Ok(ExecOutcome {
        exit_code: if timed_out {
            None
        } else {
            status.and_then(|s| s.code())
        },
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
        duration_ms: start.elapsed().as_millis() as u64,
        truncated: out_truncated || err_truncated,
        timed_out,
    })
}
