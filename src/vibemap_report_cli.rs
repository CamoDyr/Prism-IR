//! CLI front-end for `prism vibemap` (human-readable Zero-Trust X-Ray + JSON).
use std::fs;
use std::path::PathBuf;
use std::process::exit;

use crate::diagnostics::{error_json, DiagMode, Diagnostic};
use crate::vibemap;
use crate::vibemap_render;
use crate::vibemap_text;

const USAGE: &str = "Usage: prism vibemap <file.prism> [--profile auto|v09|v10|sw-gb] [--lib-dir <dir>] [--json] [--format text|json|mermaid|html] [--out <path>] [--force] [--diag-mode compact|full]";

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

pub fn run_vibemap(args: &[String]) -> ! {
    let mut file: Option<String> = None;
    let mut lib_dir: Option<PathBuf> = None;
    let mut profile = "auto".to_string();
    let mut format: Option<String> = None;
    let mut json_flag = false;
    let mut out: Option<String> = None;
    let mut diag: Option<DiagMode> = None;
    let mut force = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--force" {
            force = true;
        } else if a == "--json" {
            json_flag = true;
        } else if a == "--lib-dir" {
            if lib_dir.is_some() {
                fail_usage("Duplicate --lib-dir option", "--lib-dir");
            }
            lib_dir = Some(PathBuf::from(take_value(args, &mut i, "--lib-dir")));
        } else if a == "--profile" {
            let v = take_value(args, &mut i, "--profile");
            if !matches!(v.as_str(), "auto" | "v09" | "v10" | "sw-gb") {
                fail_usage(
                    &format!(
                        "Invalid --profile '{}': expected auto, v09, v10, or sw-gb",
                        v
                    ),
                    "--profile",
                );
            }
            profile = v;
        } else if a == "--format" {
            if format.is_some() {
                fail_usage("Duplicate --format option", "--format");
            }
            let v = take_value(args, &mut i, "--format");
            if !matches!(v.as_str(), "text" | "json" | "mermaid" | "html") {
                fail_usage(
                    &format!(
                        "Invalid --format '{}': expected text, json, mermaid, or html",
                        v
                    ),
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
        fail_usage("Missing source file argument for 'vibemap'", "vibemap");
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
    let mode = diag.unwrap_or_default();
    let result = if profile == "auto" {
        vibemap::build_map_auto(&src, lib_dir.as_deref(), mode).map(|(_, m)| m)
    } else {
        vibemap::build_map_for_profile(&src, &profile, lib_dir.as_deref(), mode)
    };
    let map = match result {
        Ok(m) => m,
        Err(errors) => {
            println!("{}", error_json(&errors));
            exit(1);
        }
    };
    if json_flag && matches!(format.as_deref(), Some("text" | "mermaid" | "html")) {
        fail_usage(
            "--json cannot be combined with a non-json --format",
            "--json",
        );
    }
    let fmt = if json_flag {
        "json"
    } else {
        format.as_deref().unwrap_or("text")
    };
    let text = match fmt {
        "json" => vibemap_render::render_json(&map),
        "mermaid" => vibemap_render::render_mermaid(&map),
        "html" => vibemap_render::render_html(&map),
        _ => vibemap_text::render_text(&map, &file),
    };
    if let Some(path) = out {
        let target = PathBuf::from(&path);
        let reserved =
            crate::backup::reserved_inputs(std::path::Path::new(&file), lib_dir.as_deref())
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
