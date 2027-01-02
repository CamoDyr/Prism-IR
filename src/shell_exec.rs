//! Step dispatcher and file steps for `prism shell` and `prism_shell_step`.

use std::fs;

use crate::mcp_json::{self, b, n, obj, s, Json};
use crate::shell_fs::{atomic_write, reject_hardlink, MAX_FILE_BYTES, MAX_SESSION_WRITE_BYTES};
use crate::shell_parse::{parse_step, StepCmd};
use crate::shell_state::ShellSession;

pub const FUEL_READ: u64 = 100;
pub const FUEL_WRITE: u64 = 100;

fn code_hint(code: &str) -> &'static str {
    match code {
        "E_SESSION_TAINT" => "Call host-only (step (reset-taint)) before write/append/exec/undo; then call prism_inspect_map (VibeMap) to inspect taint flow.",
        "E_STEP_SYNTAX" => "Send one valid (step (...)) form matching prism shell --emit-gbnf.",
        "E_FUEL_EXHAUSTED" => "Start a new session or use smaller steps.",
        "E_TOOL_DENIED" => "Launch prism-mcp with --tools-config containing an explicit whitelist.",
        "E_WRITE_QUOTA" | "E_READ_LIMIT" => {
            "Use smaller files within the 1 MiB per-file and 5 MiB session limits."
        }
        "E_PROTECTED_PATH" | "E_SANDBOX" => {
            "Use a sandbox-relative path to a regular file inside the verified sandbox."
        }
        "E_UNDO" => "Inspect snapshots and permissions, then retry undo.",
        "E_TAINT_RESET_DENIED" => {
            "Reset-taint is a host trust boundary; enable --allow-model-reset-taint explicitly."
        }
        _ if crate::mcp_hints::is_vibemap_code(code) => crate::mcp_hints::VIBEMAP_HINT,
        _ => "Inspect the deterministic shell error code and output, then retry with a valid step.",
    }
}

fn step_json(ok: bool, code: Option<&str>, tainted: bool, fuel_left: u64, output: &str) -> String {
    let hint = code.map(code_hint).unwrap_or("");
    let errors = if ok {
        Vec::new()
    } else {
        vec![obj(vec![
            ("code", s(code.unwrap_or("E_STEP"))),
            ("node", s("shell")),
            ("line", n(1)),
            ("col", n(1)),
            ("message", s(output)),
            ("hint", s(hint)),
        ])]
    };
    let fields = vec![
        ("ok", b(ok)),
        ("status", s(if ok { "ok" } else { "error" })),
        ("code", code.map(s).unwrap_or(Json::Null)),
        ("hint", s(hint)),
        ("tainted", b(tainted)),
        ("fuel_left", n(fuel_left.min(i64::MAX as u64) as i64)),
        ("output", s(output)),
        ("errors", mcp_json::arr(errors)),
    ];
    mcp_json::to_string(&obj(fields))
}

impl ShellSession {
    pub(crate) fn ok_json(&self, output: &str) -> String {
        step_json(true, None, self.tainted, self.fuel_left, output)
    }

    pub(crate) fn err_json(&self, code: &str, message: &str) -> String {
        step_json(false, Some(code), self.tainted, self.fuel_left, message)
    }

    pub(crate) fn err_with_output(&self, code: &str, message: &str, output: &str) -> String {
        let combined = if output.is_empty() {
            message.to_string()
        } else {
            format!("{}: {}", message, output)
        };
        step_json(false, Some(code), self.tainted, self.fuel_left, &combined)
    }

    /// Emit a step error without touching session state (used for invalid UTF-8 lines).
    pub fn reject(&self, code: &str, message: &str) -> String {
        self.err_json(code, message)
    }

    pub(crate) fn taint_gate(&self) -> Option<String> {
        if self.strict_taint && self.tainted {
            return Some(self.err_json(
                "E_SESSION_TAINT",
                "Session is tainted; call (step (reset-taint)) before write-file/append-file/exec",
            ));
        }
        None
    }

    /// Parse and execute one `(step (...))` command; always returns deterministic JSON.
    pub fn step_with_profile(
        &mut self,
        input: &str,
        profile: crate::v10::profile::Profile,
    ) -> String {
        let cmd = match parse_step(input) {
            Ok(cmd) => cmd,
            Err(msg) => return self.err_json("E_STEP_SYNTAX", &msg),
        };
        self.profile = profile;
        self.run_cmd(cmd)
    }

    pub fn step(&mut self, input: &str) -> String {
        let cmd = match parse_step(input) {
            Ok(cmd) => cmd,
            Err(msg) => return self.err_json("E_STEP_SYNTAX", &msg),
        };
        self.run_cmd(cmd)
    }

    fn run_cmd(&mut self, cmd: StepCmd) -> String {
        if let Err(d) = self.verify_sandbox() {
            return self.err_json(&d.code, &d.message);
        }
        match cmd {
            StepCmd::Status => self.step_status(),
            StepCmd::ResetTaint => self.step_reset_taint(),
            StepCmd::UndoSession => self.step_undo(),
            StepCmd::ReadFile(rel) => self.step_read(&rel),
            StepCmd::WriteFile(rel, content) => self.step_write(&rel, &content, false),
            StepCmd::AppendFile(rel, content) => self.step_write(&rel, &content, true),
            StepCmd::Exec { tool, args } => self.step_exec(&tool, &args),
            StepCmd::RunIr(code) => self.step_run_ir(&code),
        }
    }

    fn step_reset_taint(&mut self) -> String {
        if !self.allow_model_reset_taint {
            return self.err_json(
                "E_TAINT_RESET_DENIED",
                "reset-taint is a Host vs. Model trust boundary; model-initiated reset is disabled (host CLI `prism shell` allows it; enable explicitly with `prism-mcp --allow-model-reset-taint`)",
            );
        }
        self.tainted = false;
        self.ok_json("tainted reset")
    }

    fn step_status(&self) -> String {
        let out = format!(
            "session_id={} tainted={} fuel_left={} total_written={} strict_taint={} snapshots={}",
            self.session_id,
            self.tainted,
            self.fuel_left,
            self.total_written,
            self.strict_taint,
            self.snapshots.len()
        );
        self.ok_json(&out)
    }

    fn step_undo(&mut self) -> String {
        if let Some(err) = self.taint_gate() {
            return err;
        }
        if self.fuel_left < FUEL_WRITE {
            return self.err_json("E_FUEL_EXHAUSTED", "Session fuel exhausted");
        }
        self.fuel_left -= FUEL_WRITE;
        match self.undo_session() {
            Ok((restored, removed)) => {
                self.ok_json(&format!("restored={} removed={}", restored, removed))
            }
            Err(d) => self.err_json(&d.code, &d.message),
        }
    }

    fn step_read(&mut self, rel: &str) -> String {
        let path = match self.resolve_path(rel) {
            Ok(path) => path,
            Err(d) => return self.err_json(&d.code, &d.message),
        };
        if self.fuel_left < FUEL_READ {
            return self.err_json("E_FUEL_EXHAUSTED", "Session fuel exhausted");
        }
        self.fuel_left -= FUEL_READ;
        self.tainted = true;
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => return self.err_json("E_IO", &format!("Cannot read '{}'", rel)),
        };
        if !meta.is_file() {
            return self.err_json("E_IO", &format!("'{}' is not a regular file", rel));
        }
        if let Err(reason) = reject_hardlink(&path) {
            return self.err_json("E_SANDBOX", reason);
        }
        if meta.len() > MAX_FILE_BYTES as u64 {
            return self.err_json(
                "E_READ_LIMIT",
                &format!("File '{}' exceeds the 1 MiB read limit", rel),
            );
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => {
                return self.err_json("E_IO", &format!("Cannot read '{}' as UTF-8", rel));
            }
        };
        if text.len() > MAX_FILE_BYTES {
            return self.err_json(
                "E_READ_LIMIT",
                &format!("File '{}' exceeds the 1 MiB read limit", rel),
            );
        }
        self.ok_json(&text)
    }

    fn step_write(&mut self, rel: &str, content: &str, append: bool) -> String {
        // Path validation first: protected/sandbox rejections are reported
        // as such even in a tainted session; no write happens either way.
        let path = match self.resolve_path(rel) {
            Ok(path) => path,
            Err(d) => return self.err_json(&d.code, &d.message),
        };
        if let Some(err) = self.taint_gate() {
            return err;
        }
        let extra = content.as_bytes();
        if extra.len() > MAX_FILE_BYTES {
            return self.err_json(
                "E_WRITE_QUOTA",
                &format!("File '{}' exceeds the 1 MiB file limit", rel),
            );
        }
        let existing_meta = match fs::symlink_metadata(&path) {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return self.err_json("E_IO", &format!("Cannot inspect '{}'", rel)),
        };
        if let Some(meta) = &existing_meta {
            if !meta.is_file() {
                return self.err_json("E_IO", &format!("'{}' is not a regular file", rel));
            }
            if let Err(reason) = reject_hardlink(&path) {
                return self.err_json("E_SANDBOX", reason);
            }
        }
        let existing = if append {
            match existing_meta.as_ref() {
                Some(meta) => {
                    if meta.len().saturating_add(extra.len() as u64) > MAX_FILE_BYTES as u64 {
                        return self.err_json(
                            "E_WRITE_QUOTA",
                            &format!("Append to '{}' exceeds the 1 MiB file limit", rel),
                        );
                    }
                    match fs::read(&path) {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            return self
                                .err_json("E_IO", &format!("Cannot read '{}' for append", rel));
                        }
                    }
                }
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let added = extra.len() as u64;
        if self.total_written.saturating_add(added) > MAX_SESSION_WRITE_BYTES {
            return self.err_json("E_WRITE_QUOTA", "Session write quota (5 MiB) exceeded");
        }
        if self.fuel_left < FUEL_WRITE {
            return self.err_json("E_FUEL_EXHAUSTED", "Session fuel exhausted");
        }
        let inserted_snapshot = match self.record_original(rel, &path) {
            Ok(inserted) => inserted,
            Err(d) => return self.err_json(&d.code, &d.message),
        };
        let data = if append {
            let mut data = existing.clone();
            data.extend_from_slice(extra);
            data
        } else {
            extra.to_vec()
        };
        self.fuel_left -= FUEL_WRITE;
        if let Err(e) = atomic_write(&path, &data) {
            if let Some(key) = inserted_snapshot.as_deref() {
                self.rollback_snapshot(key);
            }
            return self.err_json("E_IO", &format!("Cannot write '{}': {}", rel, e));
        }
        self.total_written += added;
        let before = (append && existing_meta.is_some()).then_some(existing.as_slice());
        self.record_authored(&path, &data, append, before);
        let verb = if append { "appended" } else { "wrote" };
        self.ok_json(&format!("{} {} bytes to {}", verb, added, rel))
    }
}
