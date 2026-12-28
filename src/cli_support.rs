//! Small CLI support helpers shared by `prism` commands (kept out of main.rs line budget).

use std::path::PathBuf;
use std::process::exit;

use crate::backup;
use crate::diagnostics::{error_json, Diagnostic};
use crate::sandbox_guard;

/// Remove `--sandbox <dir>` from argv anywhere; validate it when present.
pub fn extract_sandbox(args: &[String]) -> Result<(Vec<String>, Option<PathBuf>), Diagnostic> {
    let mut cleaned = Vec::with_capacity(args.len());
    let mut sandbox: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--sandbox" {
            if sandbox.is_some() {
                return Err(Diagnostic::new(
                    "E_USAGE",
                    "--sandbox",
                    1,
                    1,
                    "Duplicate --sandbox option",
                    "Pass --sandbox <dir> at most once.",
                ));
            }
            if i + 1 >= args.len() || args[i + 1].is_empty() || args[i + 1].starts_with("--") {
                return Err(Diagnostic::new(
                    "E_USAGE",
                    "--sandbox",
                    1,
                    1,
                    "Missing value for --sandbox",
                    "Pass --sandbox <dir> with a safe working directory.",
                ));
            }
            i += 1;
            let candidate = PathBuf::from(&args[i]);
            let validated = sandbox_guard::validate_sandbox_dir(&candidate)?;
            sandbox = Some(validated);
        } else {
            cleaned.push(args[i].clone());
        }
        i += 1;
    }
    Ok((cleaned, sandbox))
}

pub fn cmd_undo(args: &[String]) -> ! {
    if !args.is_empty() {
        let d = Diagnostic::new(
            "E_USAGE",
            "undo",
            1,
            1,
            "Command 'undo' takes no arguments",
            "Run: prism undo",
        );
        println!("{}", error_json(&[d]));
        exit(2);
    }
    match backup::undo_last() {
        Ok((run, restored, removed)) => {
            println!(
                "{{\"status\":\"ok\",\"run\":\"{}\",\"restored\":{},\"removed\":{}}}",
                crate::diagnostics::json_escape(&run),
                restored,
                removed
            );
            exit(0);
        }
        Err(d) => {
            println!("{}", error_json(&[d]));
            exit(1);
        }
    }
}
