//! CLI dispatch for v1.0 profiles and explicit `--profile` flags.

use std::path::PathBuf;

use crate::diagnostics::{error_json, DiagMode, Diagnostic};
use crate::v10::profile::Profile;

#[path = "v10_cli_cmds.rs"]
mod cmds;
use cmds::{run_build, run_check, run_emit_gbnf, run_explain};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Rust,
    Python,
    RustNostd,
}

impl Target {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "rust" => Some(Self::Rust),
            "python" => Some(Self::Python),
            "rust-nostd" => Some(Self::RustNostd),
            _ => None,
        }
    }
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::RustNostd => "rust-nostd",
        }
    }
}

pub(crate) struct Opts {
    pub(crate) file: Option<String>,
    pub(crate) out: Option<String>,
    pub(crate) lib_dir: Option<PathBuf>,
    pub(crate) profile: Option<Profile>,
    pub(crate) target: Option<Target>,
    pub(crate) mode: Option<DiagMode>,
    pub(crate) format: Option<String>,
    pub(crate) trace: bool,
    pub(crate) force: bool,
    pub(crate) json: bool,
}

pub(crate) fn usage(code: &str, msg: &str, node: &str) -> i32 {
    let d = Diagnostic::new(code, node, 1, 1, msg, "Check prism CLI usage and options.");
    println!("{}", error_json(&[d]));
    2
}

pub(crate) fn take(args: &[String], i: &mut usize, _flag: &str) -> Option<String> {
    if *i + 1 >= args.len() || args[*i + 1].is_empty() || args[*i + 1].starts_with("--") {
        return None;
    }
    *i += 1;
    Some(args[*i].clone())
}

pub(crate) fn parse_opts(cmd: &str, args: &[String]) -> Result<Opts, i32> {
    let mut o = Opts {
        file: None,
        out: None,
        lib_dir: None,
        profile: None,
        target: None,
        mode: None,
        format: None,
        trace: false,
        force: false,
        json: false,
    };
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--profile" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage("E_USAGE", "Missing value for --profile", "--profile"));
                };
                let Some(p) = Profile::parse(&v) else {
                    return Err(usage(
                        "E_USAGE",
                        &format!("Invalid --profile '{}': expected v09, v10, or sw-gb", v),
                        "--profile",
                    ));
                };
                if o.profile.is_some() {
                    return Err(usage("E_USAGE", "Duplicate --profile option", "--profile"));
                }
                o.profile = Some(p);
            }
            "--target" if cmd == "build" || cmd == "explain" || cmd == "audit" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage("E_USAGE", "Missing value for --target", "--target"));
                };
                let Some(t) = Target::parse(&v) else {
                    return Err(usage(
                        "E_USAGE",
                        &format!(
                            "Invalid --target '{}': expected rust, python, or rust-nostd",
                            v
                        ),
                        "--target",
                    ));
                };
                if o.target.is_some() {
                    return Err(usage("E_USAGE", "Duplicate --target option", "--target"));
                }
                o.target = Some(t);
            }
            "--lib-dir" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage("E_USAGE", "Missing value for --lib-dir", "--lib-dir"));
                };
                if o.lib_dir.is_some() {
                    return Err(usage("E_USAGE", "Duplicate --lib-dir option", "--lib-dir"));
                }
                o.lib_dir = Some(PathBuf::from(v));
            }
            "--diag-mode" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage(
                        "E_USAGE",
                        "Missing value for --diag-mode",
                        "--diag-mode",
                    ));
                };
                let Some(m) = DiagMode::parse(&v) else {
                    return Err(usage(
                        "E_USAGE",
                        &format!("Invalid --diag-mode '{}': expected compact or full", v),
                        "--diag-mode",
                    ));
                };
                o.mode = Some(m);
            }
            "-o" | "--out" if cmd == "build" || cmd == "explain" || cmd == "audit" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage("E_USAGE", "Missing output path", a));
                };
                if o.out.is_some() {
                    return Err(usage("E_USAGE", "Duplicate output option", a));
                }
                o.out = Some(v);
            }
            "--force" if cmd == "build" || cmd == "explain" || cmd == "audit" => o.force = true,
            "--trace" if cmd == "audit" => o.trace = true,
            "--json" if cmd == "explain" || cmd == "audit" => o.json = true,
            "--format" if cmd == "explain" || cmd == "audit" => {
                let Some(v) = take(args, &mut i, a) else {
                    return Err(usage("E_USAGE", "Missing value for --format", "--format"));
                };
                match v.as_str() {
                    "json" | "markdown" | "md" | "text" => o.format = Some(v),
                    _ => {
                        return Err(usage(
                            "E_USAGE",
                            &format!("Invalid --format '{}': expected json or markdown/text", v),
                            "--format",
                        ))
                    }
                }
            }
            _ if a.starts_with('-') => {
                return Err(usage("E_USAGE", &format!("Unknown option '{}'", a), a))
            }
            _ if o.file.is_none() => o.file = Some(a.clone()),
            _ => return Err(usage("E_USAGE", "Too many positional arguments", a)),
        }
        i += 1;
    }
    if cmd == "build" && o.out.is_none() {
        return Err(usage(
            "E_USAGE",
            "Command 'build' requires -o <out.rs>",
            "build",
        ));
    }
    if cmd == "audit" && !o.trace {
        return Err(usage(
            "E_USAGE",
            "Command 'audit' requires --trace",
            "audit",
        ));
    }
    Ok(o)
}

pub fn try_run(args: &[String]) -> Option<i32> {
    let cmd = args.first()?.as_str();
    if !matches!(cmd, "check" | "build" | "explain" | "audit" | "emit-gbnf") {
        return None;
    }
    let has_profile = args.iter().skip(1).any(|a| a == "--profile");
    let has_nostd = cmd == "build"
        && args
            .windows(2)
            .any(|w| w[0] == "--target" && w[1] == "rust-nostd");
    if cmd == "emit-gbnf" {
        if !has_profile {
            return None;
        }
        let o = match parse_opts(cmd, &args[1..]) {
            Ok(o) => o,
            Err(c) => return Some(c),
        };
        if o.file.is_some() {
            return Some(usage(
                "E_USAGE",
                "Unexpected argument for emit-gbnf",
                "emit-gbnf",
            ));
        }
        return Some(run_emit_gbnf(&o));
    }
    if !has_profile && !has_nostd {
        return None;
    }
    let o = match parse_opts(cmd, &args[1..]) {
        Ok(o) => o,
        Err(c) => return Some(c),
    };
    if o.file.is_none() {
        return Some(usage("E_USAGE", "Missing source file argument", cmd));
    }
    Some(match cmd {
        "check" => run_check(&o),
        "build" => run_build(&o),
        "explain" | "audit" => run_explain(&o),
        _ => return None,
    })
}
