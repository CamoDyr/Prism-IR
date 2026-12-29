//! Command-line parsing for `prism-mcp`.

use std::path::PathBuf;
use std::process::exit;

use crate::sandbox_guard;

pub struct McpCli {
    pub sandbox_root: PathBuf,
    pub lib_dir: String,
    pub tools_config: Option<PathBuf>,
    pub allow_model_reset_taint: bool,
}

fn fail(message: &str) -> ! {
    eprintln!("prism-mcp: {}", message);
    exit(2);
}

fn value_at(args: &[String], i: &mut usize, flag: &str) -> String {
    if *i + 1 >= args.len() || args[*i + 1].is_empty() || args[*i + 1].starts_with("--") {
        fail(&format!("missing value for {}", flag));
    }
    *i += 1;
    args[*i].clone()
}

/// Parse MCP CLI arguments. Model-initiated `reset-taint` is denied unless
/// `--allow-model-reset-taint` is passed explicitly.
pub fn parse_cli() -> McpCli {
    let mut args: Vec<String> = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(value) => args.push(value),
            Err(_) => fail("argument is not valid Unicode"),
        }
    }
    let mut sandbox: Option<PathBuf> = None;
    let mut lib_dir = "stdlib".to_string();
    let mut tools_config: Option<PathBuf> = None;
    let mut allow_model_reset_taint = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--sandbox" => sandbox = Some(PathBuf::from(value_at(&args, &mut i, "--sandbox"))),
            "--lib-dir" => lib_dir = value_at(&args, &mut i, "--lib-dir"),
            "--tools-config" => {
                tools_config = Some(PathBuf::from(value_at(&args, &mut i, "--tools-config")))
            }
            "--allow-model-reset-taint" => allow_model_reset_taint = true,
            other => fail(&format!("unknown argument '{}'", other)),
        }
        i += 1;
    }
    let raw =
        sandbox.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let sandbox_root = match sandbox_guard::validate_sandbox_dir(&raw) {
        Ok(canon) => canon,
        Err(d) => fail(&format!("{}: {}", d.code, d.message)),
    };
    McpCli {
        sandbox_root,
        lib_dir,
        tools_config,
        allow_model_reset_taint,
    }
}
