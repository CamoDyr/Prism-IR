//! CLI entry point for `prism [--sandbox <dir>] shell ...`.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::exit;

use crate::diagnostics::{error_json, Diagnostic};
use crate::exec_guard;
use crate::sandbox_guard;
use crate::shell_gbnf;
use crate::shell_state::ShellSession;

const USAGE: &str = "Usage: prism [--sandbox <dir>] shell [--lib-dir <dir>] [--tools-config <file>] [--no-strict-taint] [--no-reset-taint] [--emit-gbnf]";

fn fail(code: &str, node: &str, message: impl Into<String>, hint: &str) -> ! {
    let d = Diagnostic::new(code, node, 1, 1, message, hint);
    println!("{}", error_json(&[d]));
    exit(2);
}

fn normalize_cwd(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

fn value_at(args: &[String], i: &mut usize, flag: &str) -> String {
    if *i + 1 >= args.len() || args[*i + 1].is_empty() || args[*i + 1].starts_with("--") {
        fail(
            "E_USAGE",
            flag,
            format!("Missing value for {}", flag),
            USAGE,
        );
    }
    *i += 1;
    args[*i].clone()
}

pub fn run_shell(args: &[String]) -> ! {
    let mut lib_dir = "stdlib".to_string();
    let mut tools_config: Option<String> = None;
    let mut strict_taint = true;
    let mut no_reset_taint = false;
    let mut emit_gbnf = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--lib-dir" => lib_dir = value_at(args, &mut i, "--lib-dir"),
            "--tools-config" => tools_config = Some(value_at(args, &mut i, "--tools-config")),
            "--no-strict-taint" => strict_taint = false,
            "--no-reset-taint" => no_reset_taint = true,
            "--emit-gbnf" => emit_gbnf = true,
            other => fail(
                "E_USAGE",
                other,
                format!("Unknown shell option '{}'", other),
                USAGE,
            ),
        }
        i += 1;
    }
    if emit_gbnf {
        if no_reset_taint {
            print!("{}", shell_gbnf::grammar_no_reset_taint());
        } else {
            print!("{}", shell_gbnf::grammar());
        }
        exit(0);
    }
    let cwd = normalize_cwd(std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let root = match sandbox_guard::validate_sandbox_dir(&cwd) {
        Ok(root) => root,
        Err(d) => fail(&d.code, &d.node, d.message, &d.hint),
    };
    let tools = match tools_config {
        None => None,
        Some(path) => match exec_guard::load_config(Path::new(&path), &root) {
            Ok(config) => Some(config),
            Err(d) => fail(&d.code, &d.node, d.message, &d.hint),
        },
    };
    let sandbox_id = match sandbox_guard::capture_sandbox_identity(&root) {
        Ok(id) => id,
        Err(d) => fail(&d.code, &d.node, d.message, &d.hint),
    };
    let mut session = ShellSession::new(root, sandbox_id, strict_taint, lib_dir, tools);
    session.allow_model_reset_taint = !no_reset_taint;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut out = stdout.lock();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        let read = match reader.read_until(b'\n', &mut buf) {
            Ok(n) => n,
            Err(_) => break,
        };
        if read == 0 {
            break;
        }
        while matches!(buf.last(), Some(b'\n' | b'\r')) {
            buf.pop();
        }
        if buf.is_empty() {
            continue;
        }
        let response = match std::str::from_utf8(&buf) {
            Ok(line) => {
                let trimmed = line.trim_matches(|c: char| c.is_ascii_whitespace());
                if trimmed.is_empty() {
                    continue;
                }
                session.step(trimmed)
            }
            Err(_) => session.reject("E_STEP_SYNTAX", "step line is not valid UTF-8"),
        };
        if writeln!(out, "{}", response).is_err() {
            break;
        }
        let _ = out.flush();
    }
    exit(0);
}
