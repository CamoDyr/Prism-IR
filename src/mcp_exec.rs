//! Process/workdir helpers for the std-only MCP server.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::process_guard::{run_contained_status, spawn_reader, ProcessTree};

static WORK_COUNTER: AtomicU64 = AtomicU64::new(1);
const MAX_COMMAND_OUTPUT_BYTES: usize = 1_048_576;

pub struct ExecResult {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub spawned: bool,
    pub error: Option<String>,
}

impl ExecResult {
    pub fn success(&self) -> bool {
        !self.timed_out && self.code == Some(0)
    }
    pub fn combined(&self) -> String {
        let mut out = self.stdout.clone();
        if !self.stderr.is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&self.stderr);
        }
        out
    }
}

/// Clear the child environment and forward only minimal platform base variables.
pub fn apply_safe_env(cmd: &mut Command) {
    cmd.env_clear();
    #[cfg(windows)]
    let keys: &[&str] = &["PATH", "SYSTEMROOT", "COMSPEC", "TEMP", "TMP"];
    #[cfg(not(windows))]
    let keys: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG"];
    for key in keys {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
}

pub fn run_command(cmd: &mut Command, cwd: &Path, timeout: Duration) -> Result<ExecResult, String> {
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut tree = ProcessTree::configure(cmd)
        .map_err(|e| format!("failed to contain process tree: {}", e))?;
    let mut child = cmd.spawn().map_err(|e| format!("spawn failed: {}", e))?;
    if let Err(e) = tree.attach(&child) {
        tree.terminate(&mut child);
        return Ok(ExecResult {
            code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
            spawned: true,
            error: Some(format!("failed to contain process tree after spawn: {}", e)),
        });
    }
    let stdout_rx = spawn_reader(
        child.stdout.take().expect("stdout pipe"),
        MAX_COMMAND_OUTPUT_BYTES,
    );
    let stderr_rx = spawn_reader(
        child.stderr.take().expect("stderr pipe"),
        MAX_COMMAND_OUTPUT_BYTES,
    );
    let start = Instant::now();
    let deadline = start + timeout;
    let mut timed_out = false;
    let mut grace_deadline = None;
    let mut status = None;
    let mut tree_done = false;
    let mut stdout_result = None;
    let mut stderr_result = None;
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(done)) => status = Some(done),
                Ok(None) => {}
                Err(e) => {
                    tree.terminate(&mut child);
                    return Ok(ExecResult {
                        code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        timed_out: false,
                        spawned: true,
                        error: Some(format!("wait failed after spawn: {}", e)),
                    });
                }
            }
        }
        if status.is_some() && !tree_done {
            tree.terminate(&mut child);
            tree_done = true;
        }
        if stdout_result.is_none() {
            if let Ok(value) = stdout_rx.try_recv() {
                stdout_result = Some(value);
            }
        }
        if stderr_result.is_none() {
            if let Ok(value) = stderr_rx.try_recv() {
                stderr_result = Some(value);
            }
        }
        if status.is_some() && stdout_result.is_some() && stderr_result.is_some() {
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
        std::thread::sleep(Duration::from_millis(5));
    }
    let stdout = stdout_result.map(|(bytes, _)| bytes).unwrap_or_default();
    let stderr = stderr_result.map(|(bytes, _)| bytes).unwrap_or_default();
    Ok(ExecResult {
        code: if timed_out {
            None
        } else {
            status.and_then(|done| done.code())
        },
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
        spawned: true,
        error: None,
    })
}

pub fn find_python() -> (String, Vec<String>) {
    if let Ok(path) = env::var("PRISM_PYTHON") {
        if !path.trim().is_empty() {
            return (path, Vec::new());
        }
    }
    let candidates: [(&str, Vec<&str>); 4] = [
        ("python", vec![]),
        ("python3", vec![]),
        ("py", vec!["-3.12"]),
        ("py", vec!["-3"]),
    ];
    for (exe, args) in candidates {
        let mut probe = Command::new(exe);
        probe
            .args(&args)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_safe_env(&mut probe);
        let ok = run_contained_status(&mut probe, Duration::from_secs(5)).unwrap_or(false);
        if ok {
            return (
                exe.to_string(),
                args.into_iter().map(String::from).collect(),
            );
        }
    }
    ("python".to_string(), Vec::new())
}

pub fn create_workdir(sandbox_root: &Path) -> Result<PathBuf, String> {
    let base = sandbox_root.join(".prism_mcp");
    fs::create_dir_all(&base).map_err(|e| format!("cannot create MCP work root: {}", e))?;
    let id = WORK_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = base.join(format!("run-{}-{}", std::process::id(), id));
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create MCP workdir: {}", e))?;
    Ok(dir)
}

pub fn cleanup_workdir(workdir: &Path) {
    let _ = fs::remove_dir_all(workdir);
    if let Some(parent) = workdir.parent() {
        let _ = fs::remove_dir(parent);
    }
}

pub fn resolve_lib_dir(input: &str, sandbox_root: &Path) -> Option<PathBuf> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if p.is_absolute() {
        candidates.push(p.to_path_buf());
    } else {
        if let Ok(cwd) = env::current_dir() {
            candidates.push(cwd.join(p));
        }
        candidates.push(sandbox_root.join(p));
    }
    if let Ok(exe) = env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..5 {
            match dir {
                Some(d) => {
                    if !p.is_absolute() {
                        candidates.push(d.join(p));
                    }
                    dir = d.parent().map(Path::to_path_buf);
                }
                None => break,
            }
        }
    }
    candidates.into_iter().find(|c| c.is_dir())
}

fn lib_io(message: impl Into<String>, hint: impl Into<String>) -> crate::diagnostics::Diagnostic {
    crate::diagnostics::Diagnostic::new("E_LIB_IO", "lib_dir", 1, 1, message, hint)
}

/// Canonicalize `lib_dir` for `prism_run` and reject paths outside the sandbox or the
/// configured default library root (RT26).
pub fn resolve_lib_dir_checked(
    input: &str,
    sandbox_root: &Path,
    configured_default: &str,
    explicit: bool,
) -> Result<Option<PathBuf>, crate::diagnostics::Diagnostic> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let Some(found) = resolve_lib_dir(trimmed, sandbox_root) else {
        if explicit {
            return Err(lib_io(
                format!("Library directory '{}' was not found", trimmed),
                "Pass an existing library directory inside the sandbox.",
            ));
        }
        return Ok(None);
    };
    let canon = fs::canonicalize(&found).map_err(|e| {
        lib_io(
            format!("Cannot canonicalize library directory '{}': {}", trimmed, e),
            "Check sandbox/library directory permissions and symlinks.",
        )
    })?;
    let sandbox_canon = fs::canonicalize(sandbox_root).map_err(|e| {
        lib_io(
            format!(
                "Cannot canonicalize sandbox '{}': {}",
                sandbox_root.display(),
                e
            ),
            "Check sandbox directory permissions.",
        )
    })?;
    let mut allowed = vec![sandbox_canon];
    if let Some(default) = resolve_lib_dir(configured_default.trim(), sandbox_root) {
        if let Ok(default_canon) = fs::canonicalize(&default) {
            allowed.push(default_canon);
        }
    }
    if !allowed.iter().any(|root| canon.starts_with(root)) {
        return Err(lib_io(
            format!(
                "Library directory '{}' escapes the sandbox/library root",
                trimmed
            ),
            "Use a library directory inside the sandbox or the configured --lib-dir.",
        ));
    }
    Ok(Some(canon))
}
