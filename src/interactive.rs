//! Friendly interactive mode used when `prism.exe` is started without arguments
//! in a terminal (for example by double-clicking it on Windows), or when a single
//! `.prism` file is dropped onto the executable.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::exit;

use prism::diagnostics::Diagnostic;

const EXAMPLE: &str = r#"(fn accuracy ((hits u32) (total u32)) -> f64
  (cap none)
  (pre (> total 0))
  (post (and (>= result 0.0) (<= result 100.0)))
  (example (hits 50) (total 100) => 50.0)
  (example (hits 0) (total 10) => 0.0)
  (ret (* (/ (to-f64 hits) (to-f64 total)) 100.0)))
"#;

fn banner() {
    println!("Prism-IR compiler v{}", env!("CARGO_PKG_VERSION"));
    println!("S-expression IR -> safe Rust (#![forbid(unsafe_code)])");
}

fn read_line(prompt: &str) -> Option<String> {
    print!("{}", prompt);
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(
            line.trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim()
                .to_string(),
        ),
    }
}

fn ask(prompt: &str) -> Option<String> {
    read_line(prompt)
}

fn pause() {
    let _ = read_line("\nPress Enter to continue...");
}

pub fn run() -> ! {
    banner();
    loop {
        println!();
        println!("What do you want to do?");
        println!("  1) Check a Prism-IR file (.prism)");
        println!("  2) Build a Prism-IR file into Rust (.rs)");
        println!("  3) Try a built-in example");
        println!("  4) Show the GBNF grammar");
        println!("  5) Exit");
        let Some(choice) = ask("Enter 1-5: ") else {
            exit(0);
        };
        match choice.as_str() {
            "1" => {
                if let Some(path) = ask("Path to .prism file: ") {
                    if !path.is_empty() {
                        check_file(&path);
                    }
                }
            }
            "2" => {
                if let Some(path) = ask("Path to .prism file: ") {
                    if !path.is_empty() {
                        build_file(&path);
                    }
                }
            }
            "3" => try_example(),
            "4" => println!("\n{}", prism::gbnf::grammar()),
            "5" | "q" | "quit" | "exit" => exit(0),
            "" => continue,
            _ => println!("Please enter a number from 1 to 5."),
        }
        pause();
    }
}

pub fn run_check_file(path: &str) -> ! {
    banner();
    check_file(path);
    pause();
    exit(0);
}

fn load(path: &str) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Cannot read '{}': {}", path, e))?;
    String::from_utf8(bytes).map_err(|_| format!("File '{}' is not valid UTF-8", path))
}

fn find_lib_dir(path: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.to_path_buf());
        }
    }
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            candidates.push(parent.to_path_buf());
        }
    }
    candidates
        .into_iter()
        .map(|base| base.join("stdlib"))
        .find(|dir| dir.is_dir())
}

fn print_errors(errors: &[Diagnostic]) {
    println!("\nFAILED: found {} error(s):", errors.len());
    for e in errors {
        println!(
            " - [{}] line {}, column {}: {}",
            e.code, e.line, e.col, e.message
        );
        if !e.hint.is_empty() {
            println!("   Hint: {}", e.hint);
        }
    }
}

fn check_file(path: &str) {
    let src = match load(path) {
        Ok(src) => src,
        Err(message) => {
            println!("\n{}", message);
            return;
        }
    };
    let result = match find_lib_dir(path) {
        Some(dir) => prism::check_source_with_lib_dir(&src, &dir),
        None => prism::check_source(&src),
    };
    match result {
        Ok(functions) => {
            println!(
                "\nOK: '{}' is valid Prism-IR ({} function(s)).",
                path, functions
            )
        }
        Err(errors) => print_errors(&errors),
    }
}

fn build_file(path: &str) {
    let src = match load(path) {
        Ok(src) => src,
        Err(message) => {
            println!("\n{}", message);
            return;
        }
    };
    let compiled = match find_lib_dir(path) {
        Some(dir) => prism::compile_source_with_lib_dir(&src, &dir),
        None => prism::compile_source(&src),
    };
    let compiled = match compiled {
        Ok(compiled) => compiled,
        Err(errors) => {
            print_errors(&errors);
            return;
        }
    };
    let mut out = PathBuf::from(path);
    out.set_extension("rs");
    let manifest = format!("{}.manifest.json", out.display());
    if let Err(e) = fs::write(&out, compiled.rust.as_bytes()) {
        println!("\nCannot write '{}': {}", out.display(), e);
        return;
    }
    if let Err(e) = fs::write(&manifest, compiled.manifest.as_bytes()) {
        println!("\nCannot write '{}': {}", manifest, e);
        return;
    }
    println!(
        "\nOK: built '{}' ({} function(s)).",
        path, compiled.functions
    );
    println!("Rust output: {}", out.display());
    println!("Manifest:    {}", manifest);
}

fn try_example() {
    match prism::compile_source(EXAMPLE) {
        Ok(compiled) => {
            println!(
                "\nBuilt-in example compiled successfully ({} function(s)).",
                compiled.functions
            );
            println!("--- generated Rust ---");
            print!("{}", compiled.rust);
            println!("---------------------");
        }
        Err(errors) => print_errors(&errors),
    }
}
