//! `prism catalog` and `prism emit-gbnf` command front-ends.

use std::path::PathBuf;
use std::process::exit;

use crate::{report_compile_errors, take_value, usage_error};

pub(crate) fn cmd_catalog(args: &[String]) {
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

pub(crate) fn cmd_emit_gbnf(args: &[String]) {
    if !args.is_empty() {
        usage_error("Command 'emit-gbnf' takes no arguments", "emit-gbnf");
    }
    print!("{}", prism::gbnf::grammar());
    exit(0);
}
