//! CLI front-end for `prism explain` and `prism audit --trace`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

use crate::diagnostics::{error_json, DiagMode, Diagnostic};

const USAGE: &str = "Usage: prism explain <file.prism> [--lib-dir <dir>] [--diag-mode compact|full] [--format markdown|json|text] [--json] [--out <path>] [--force] | prism audit --trace <file.prism> [--lib-dir <dir>] [--diag-mode compact|full] [--format markdown|json|text] [--json] [--out <path>] [--force] (--force never overrides protected, source, library, duplicate, or manifest-alias outputs)";

fn fail_usage(message: &str, node: &str) -> ! {
    let d = Diagnostic::new("E_USAGE", node, 1, 1, message, USAGE);
    println!("{}", error_json(&[d]));
    exit(2);
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> String {
    if *i + 1 >= args.len() || args[*i + 1].starts_with("--") {
        fail_usage(&format!("Missing value for {}", flag), flag);
    }
    *i += 1;
    args[*i].clone()
}

fn run(command: &str, args: &[String]) -> ! {
    let is_audit = command == "audit";
    let mut file: Option<String> = None;
    let mut lib_dir: Option<PathBuf> = None;
    let mut mode: Option<DiagMode> = None;
    let mut format: Option<String> = None;
    let mut out: Option<String> = None;
    let mut trace = false;
    let mut force = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--trace" {
            if trace {
                fail_usage("Duplicate --trace option", "--trace");
            }
            trace = true;
        } else if a == "--force" {
            force = true;
        } else if a == "--json" {
            format = Some("json".to_string());
        } else if a == "--format" {
            let v = take_value(args, &mut i, "--format");
            match v.as_str() {
                "json" | "markdown" | "md" | "text" => format = Some(v),
                _ => fail_usage(
                    &format!("Invalid --format '{}': expected json or markdown/text", v),
                    "--format",
                ),
            }
        } else if a == "--out" || a == "-o" {
            if out.is_some() {
                fail_usage("Duplicate output option", a);
            }
            out = Some(take_value(args, &mut i, a));
        } else if a == "--lib-dir" {
            if lib_dir.is_some() {
                fail_usage("Duplicate --lib-dir option", "--lib-dir");
            }
            lib_dir = Some(PathBuf::from(take_value(args, &mut i, "--lib-dir")));
        } else if a == "--diag-mode" {
            let v = take_value(args, &mut i, "--diag-mode");
            match DiagMode::parse(&v) {
                Some(m) => mode = Some(m),
                None => fail_usage(
                    &format!("Invalid --diag-mode '{}': expected compact or full", v),
                    "--diag-mode",
                ),
            }
        } else if a.starts_with('-') {
            fail_usage(&format!("Unknown option '{}'", a), a);
        } else if file.is_none() {
            file = Some(a.clone());
        } else {
            fail_usage("Too many positional arguments", a);
        }
        i += 1;
    }
    if is_audit && !trace {
        fail_usage("Command 'audit' requires --trace", "audit");
    }
    let Some(file) = file else {
        fail_usage(
            &format!("Missing source file argument for '{}'", command),
            command,
        );
    };
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(e) => {
            let d = Diagnostic::new(
                "E_IO",
                &file,
                1,
                1,
                format!("Failed to read source file '{}': {}", file, e),
                "Check that the path exists and is readable.",
            );
            println!("{}", error_json(&[d]));
            exit(1);
        }
    };
    let src = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            let d = Diagnostic::new(
                "E_IO",
                &file,
                1,
                1,
                format!("Source file '{}' is not valid UTF-8", file),
                "Save the .prism module with UTF-8 encoding.",
            );
            println!("{}", error_json(&[d]));
            exit(1);
        }
    };
    let report = crate::explain::explain_source_with_mode(
        &src,
        lib_dir.as_deref(),
        mode.unwrap_or_default(),
    );
    let fmt = format.as_deref().unwrap_or("markdown");
    let text = if fmt == "json" {
        crate::explain::render_json(&report)
    } else {
        crate::explain::render_markdown(&report)
    };
    if let Some(path) = out {
        let target = PathBuf::from(&path);
        let reserved = crate::backup::reserved_inputs(Path::new(&file), lib_dir.as_deref())
            .unwrap_or_else(|d| {
                println!("{}", error_json(&[d]));
                exit(2);
            });
        if let Err(d) = crate::backup::write_outputs_code_reserved(
            &[(&target, text.as_bytes())],
            &reserved,
            force,
            "E_IO_WRITE",
        ) {
            println!("{}", error_json(&[d]));
            exit(2);
        }
    } else {
        print!("{}", text);
    }
    exit(if report.ok { 0 } else { 1 });
}

pub fn run_explain(args: &[String]) -> ! {
    run("explain", args)
}

pub fn run_audit(args: &[String]) -> ! {
    run("audit", args)
}
