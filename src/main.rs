//! Prism-IR v0.4 command-line interface (LEL libraries and catalog).

use std::fs;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::exit;

use prism::diagnostics::{build_ok_json, check_ok_json, error_json, DiagMode, Diagnostic};
use prism::Backend;

mod interactive;

const USAGE: &str = "Usage: prism check <file.prism> [--lib-dir <dir>] [--diag-mode compact|full] | prism build <file.prism> -o <out.rs> [--target rust|python] [--lib-dir <dir>] [--diag-mode compact|full] [--force] | prism explain <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force] | prism audit --trace <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force] | prism map <file.prism> [--lib-dir <dir>] [--format html|json|mermaid] [--out <path>] [--force] | prism undo | prism catalog --lib-dir <dir> [--compact] | prism emit-gbnf | prism shell [--lib-dir <dir>] [--tools-config <file>] [--no-strict-taint] [--emit-gbnf] | (global: --sandbox <dir>)";

fn usage_error(message: &str, node: &str) -> ! {
    let d = Diagnostic::new(
        "E_USAGE",
        if node.is_empty() { "cli" } else { node },
        1,
        1,
        message,
        USAGE,
    );
    println!("{}", error_json(&[d]));
    exit(2);
}

fn io_error(code: &str, path: &str, message: &str, hint: &str) -> ! {
    let d = Diagnostic::new(code, path, 1, 1, message, hint);
    println!("{}", error_json(&[d]));
    exit(if code == "E_IO_WRITE" { 2 } else { 1 });
}

fn read_source(path: &str) -> String {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => io_error(
            "E_IO",
            path,
            &format!("Failed to read source file '{}': {}", path, e),
            "Check that the path exists and is readable.",
        ),
    };
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => io_error(
            "E_IO",
            path,
            &format!("Source file '{}' is not valid UTF-8", path),
            "Save the .prism module with UTF-8 encoding.",
        ),
    }
}

fn report_compile_errors(errors: &[Diagnostic]) -> ! {
    println!("{}", error_json(errors));
    exit(1);
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> String {
    if *i + 1 >= args.len() || args[*i + 1].is_empty() || args[*i + 1].starts_with("--") {
        usage_error(&format!("Missing value for {}", flag), flag);
    }
    *i += 1;
    args[*i].clone()
}

struct CommonArgs {
    file: String,
    out: Option<String>,
    lib_dir: Option<PathBuf>,
    diag_mode: DiagMode,
    target: Backend,
    force: bool,
}

fn parse_common(args: &[String], need_out: bool) -> CommonArgs {
    let mut file: Option<String> = None;
    let mut out: Option<String> = None;
    let mut lib_dir: Option<PathBuf> = None;
    let mut diag_mode: Option<DiagMode> = None;
    let mut target: Option<Backend> = None;
    let mut force = false;
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if a == "-o" && need_out {
            if out.is_some() {
                usage_error("Duplicate -o option", "-o");
            }
            let v = take_value(args, &mut i, "-o");
            out = Some(v);
        } else if a == "--force" && need_out {
            force = true;
        } else if a == "--target" && need_out {
            if target.is_some() {
                usage_error("Duplicate --target option", "--target");
            }
            let v = take_value(args, &mut i, "--target");
            match Backend::parse(&v) {
                Some(b) => target = Some(b),
                None => usage_error(
                    &format!("Invalid --target '{}': expected rust or python", v),
                    "--target",
                ),
            }
        } else if a == "--lib-dir" {
            if lib_dir.is_some() {
                usage_error("Duplicate --lib-dir option", "--lib-dir");
            }
            let v = take_value(args, &mut i, "--lib-dir");
            lib_dir = Some(PathBuf::from(v));
        } else if a == "--diag-mode" {
            if diag_mode.is_some() {
                usage_error("Duplicate --diag-mode option", "--diag-mode");
            }
            let v = take_value(args, &mut i, "--diag-mode");
            match DiagMode::parse(&v) {
                Some(m) => diag_mode = Some(m),
                None => usage_error(
                    &format!("Invalid --diag-mode '{}': expected compact or full", v),
                    "--diag-mode",
                ),
            }
        } else if a.starts_with('-') {
            usage_error(&format!("Unknown option '{}'", a), a);
        } else if file.is_none() {
            file = Some(a.clone());
        } else {
            usage_error("Too many positional arguments", a);
        }
        i += 1;
    }
    let Some(file) = file else {
        usage_error("Missing source file argument", "cli");
    };
    if need_out && out.is_none() {
        usage_error("Command 'build' requires -o <out.rs>", "build");
    }
    CommonArgs {
        file,
        out,
        lib_dir,
        diag_mode: diag_mode.unwrap_or_default(),
        target: target.unwrap_or_default(),
        force,
    }
}

fn cmd_check(args: &[String]) {
    let a = parse_common(args, false);
    let src = read_source(&a.file);
    let result = prism::check_source_with_mode(&src, a.lib_dir.as_deref(), a.diag_mode);
    match result {
        Ok(functions) => {
            println!("{}", check_ok_json(functions));
            exit(0);
        }
        Err(errors) => report_compile_errors(&errors),
    }
}

fn cmd_build(args: &[String]) {
    let a = parse_common(args, true);
    let out_path = a.out.as_deref().unwrap();
    let manifest_path = format!("{}.manifest.json", out_path);
    let src = read_source(&a.file);
    let compiled =
        prism::compile_source_with_target(&src, a.lib_dir.as_deref(), a.diag_mode, a.target);
    let compiled = match compiled {
        Ok(c) => c,
        Err(errors) => report_compile_errors(&errors),
    };
    let out_buf = PathBuf::from(out_path);
    let man_buf = PathBuf::from(&manifest_path);
    if let Err(d) = prism::backup::write_outputs_code(
        &[
            (&out_buf, compiled.rust.as_bytes()),
            (&man_buf, compiled.manifest.as_bytes()),
        ],
        a.force,
        "E_IO",
    ) {
        println!("{}", error_json(&[d]));
        exit(2);
    }
    println!(
        "{}",
        build_ok_json(out_path, &manifest_path, compiled.functions)
    );
    exit(0);
}

fn cmd_catalog(args: &[String]) {
    let mut lib_dir: Option<PathBuf> = None;
    let mut compact = false;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--compact" {
            if compact {
                usage_error("Duplicate --compact option", "--compact");
            }
            compact = true;
        } else if args[i] == "--lib-dir" {
            if lib_dir.is_some() {
                usage_error("Duplicate --lib-dir option", "--lib-dir");
            }
            let v = take_value(args, &mut i, "--lib-dir");
            lib_dir = Some(PathBuf::from(v));
        } else {
            usage_error(
                &format!("Unexpected catalog argument '{}'", args[i]),
                &args[i],
            );
        }
        i += 1;
    }
    let Some(dir) = lib_dir else {
        usage_error("Command 'catalog' requires --lib-dir <dir>", "catalog");
    };
    match prism::catalog::catalog(&dir, compact) {
        Ok(text) => {
            print!("{}", text);
            exit(0);
        }
        Err(errors) => report_compile_errors(&errors),
    }
}

fn cmd_emit_gbnf(args: &[String]) {
    if !args.is_empty() {
        usage_error("Command 'emit-gbnf' takes no arguments", "emit-gbnf");
    }
    print!("{}", prism::gbnf::grammar());
    exit(0);
}

fn collect_args() -> Vec<String> {
    let mut out = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(value) => out.push(value),
            Err(_) => usage_error("Argument is not valid Unicode", "cli"),
        }
    }
    out
}

fn main() {
    let raw = collect_args();
    let args: Vec<String> = match prism::cli_support::extract_sandbox(&raw) {
        Ok((cleaned, sandbox)) => {
            if let Some(dir) = sandbox {
                if let Err(e) = std::env::set_current_dir(&dir) {
                    let d = Diagnostic::new(
                        "E_SANDBOX",
                        &dir.to_string_lossy(),
                        1,
                        1,
                        format!("Cannot enter sandbox directory '{}': {}", dir.display(), e),
                        "Choose an accessible safe working directory.",
                    );
                    println!("{}", error_json(&[d]));
                    exit(2);
                }
            }
            cleaned
        }
        Err(d) => {
            println!("{}", error_json(&[d]));
            exit(2);
        }
    };
    let terminal = std::io::stdin().is_terminal();
    if args.is_empty() && terminal {
        interactive::run();
    }
    if args.len() == 1 && terminal && args[0].ends_with(".prism") {
        interactive::run_check_file(&args[0]);
    }
    if args.is_empty() {
        usage_error("Missing command", "cli");
    }
    if let Some(code) = prism::v10::cli::try_run(&args) {
        exit(code);
    }
    match args[0].as_str() {
        "check" => cmd_check(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "explain" => prism::explain_cli::run_explain(&args[1..]),
        "audit" => prism::explain_cli::run_audit(&args[1..]),
        "map" => prism::vibemap_cli::run_map(&args[1..]),
        "undo" => prism::cli_support::cmd_undo(&args[1..]),
        "catalog" => cmd_catalog(&args[1..]),
        "emit-gbnf" => cmd_emit_gbnf(&args[1..]),
        "shell" => prism::shell_cli::run_shell(&args[1..]),
        other => usage_error(&format!("Unknown command '{}'", other), other),
    }
}
