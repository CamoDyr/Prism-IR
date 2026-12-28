//! Process/workdir helpers for the std-only MCP server.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static WORK_COUNTER: AtomicU64 = AtomicU64::new(1);

pub struct ExecResult {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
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

fn drain_pipe<R: std::io::Read>(pipe: Option<R>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut reader) = pipe {
        let _ = reader.read_to_end(&mut buf);
    }
    buf
}

pub fn run_command(cmd: &mut Command, cwd: &Path, timeout: Duration) -> Result<ExecResult, String> {
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("spawn failed: {}", e))?;
    // Drain both pipes concurrently with the child: waiting first and reading only after exit
    // deadlocks as soon as the child fills a pipe buffer (~64 KiB on Windows).
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || drain_pipe(stdout_pipe));
    let stderr_reader = std::thread::spawn(move || drain_pipe(stderr_pipe));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(ExecResult {
                        code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        timed_out: true,
                    });
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait failed: {}", e));
            }
        }
    };
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    Ok(ExecResult {
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out: false,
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
        let ok = probe.status().map(|s| s.success()).unwrap_or(false);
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
