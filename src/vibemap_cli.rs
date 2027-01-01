//! CLI front-end for `prism map` (VibeMap Native MVP).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

use crate::diagnostics::{error_json, DiagMode, Diagnostic};
use crate::vibemap;
use crate::vibemap_render;

const USAGE: &str = "Usage: prism map <file.prism> [--lib-dir <dir>] [--format html|json|mermaid] [--out <path>] [--force] (--force never overrides protected, source, library, duplicate, or manifest-alias outputs)";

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

fn io_error(code: &str, path: &str, message: String, hint: &str) -> ! {
    let d = Diagnostic::new(code, path, 1, 1, message, hint);
    println!("{}", error_json(&[d]));
    exit(if code == "E_IO_WRITE" { 2 } else { 1 });
}

pub fn run_map(args: &[String]) -> ! {
    let mut file: Option<String> = None;
    let mut lib_dir: Option<PathBuf> = None;
    let mut format: Option<String> = None;
    let mut out: Option<String> = None;
    let mut diag: Option<DiagMode> = None;
    let mut force = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--force" {
            force = true;
        } else if a == "--lib-dir" {
            if lib_dir.is_some() {
                fail_usage("Duplicate --lib-dir option", "--lib-dir");
            }
            lib_dir = Some(PathBuf::from(take_value(args, &mut i, "--lib-dir")));
        } else if a == "--format" {
            if format.is_some() {
                fail_usage("Duplicate --format option", "--format");
            }
            let v = take_value(args, &mut i, "--format");
            if !matches!(v.as_str(), "html" | "json" | "mermaid") {
                fail_usage(
                    &format!("Invalid --format '{}': expected html, json, or mermaid", v),
                    "--format",
                );
            }
            format = Some(v);
        } else if a == "--out" || a == "-o" {
            if out.is_some() {
                fail_usage("Duplicate --out option", a);
            }
            out = Some(take_value(args, &mut i, a));
        } else if a == "--diag-mode" {
            let v = take_value(args, &mut i, "--diag-mode");
            match DiagMode::parse(&v) {
                Some(m) => diag = Some(m),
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
    let Some(file) = file else {
        fail_usage("Missing source file argument for 'map'", "map");
    };
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(e) => io_error(
            "E_IO",
            &file,
            format!("Failed to read source file '{}': {}", file, e),
            "Check that the path exists and is readable.",
        ),
    };
    let src = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => io_error(
            "E_IO",
            &file,
            format!("Source file '{}' is not valid UTF-8", file),
            "Save the .prism module with UTF-8 encoding.",
        ),
    };
    let map = match vibemap::build_map(&src, lib_dir.as_deref(), diag.unwrap_or_default()) {
        Ok(m) => m,
        Err(errors) => {
            println!("{}", error_json(&errors));
            exit(1);
        }
    };
    let fmt = format.as_deref().unwrap_or("html");
    let text = match fmt {
        "json" => vibemap_render::render_json(&map),
        "mermaid" => vibemap_render::render_mermaid(&map),
        _ => vibemap_render::render_html(&map),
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
    exit(0);
}
