//! Command implementations for the v1.0 CLI.

use std::fs;
use std::path::PathBuf;

use crate::backup;
use crate::diagnostics::{build_ok_json, check_ok_json, error_json, Diagnostic};
use crate::v10::profile::Profile;
use crate::Backend;

use super::{usage, Opts, Target};

fn read_source(path: &str) -> Result<String, i32> {
    match fs::read(path) {
        Ok(b) => String::from_utf8(b).map_err(|_| {
            let d = Diagnostic::new(
                "E_IO",
                path,
                1,
                1,
                "Source file is not valid UTF-8",
                "Save the module as UTF-8.",
            );
            println!("{}", error_json(&[d]));
            1
        }),
        Err(e) => {
            let d = Diagnostic::new(
                "E_IO",
                path,
                1,
                1,
                format!("Failed to read source file '{}': {}", path, e),
                "Check the path is readable.",
            );
            println!("{}", error_json(&[d]));
            Err(1)
        }
    }
}

fn check_target(profile: Profile, target: Option<Target>) -> Result<Option<Target>, i32> {
    let effective = if profile.is_sw_gb() {
        target.or(Some(Target::RustNostd))
    } else {
        target.or(Some(Target::Rust))
    };
    if profile.is_sw_gb() && effective != Some(Target::RustNostd) {
        return Err(usage(
            "E_PROFILE_TARGET",
            "Profile sw-gb accepts only --target rust-nostd",
            "--target",
        ));
    }
    if !profile.is_sw_gb() && effective == Some(Target::RustNostd) {
        return Err(usage(
            "E_PROFILE_TARGET",
            "--target rust-nostd requires --profile sw-gb",
            "--target",
        ));
    }
    Ok(effective)
}

fn build_stub(
    profile: Profile,
    target: Target,
    source: &str,
    functions: usize,
    tests: usize,
) -> (String, String, String, String) {
    let head = match (profile, target) {
        (Profile::SwGb, Target::RustNostd) => "#![no_std]\n#![forbid(unsafe_code)]\n// Prism-IR v1.0 codegen stub (Phase 3) profile=sw-gb target=rust-nostd\n",
        (_, Target::Python) => "# Prism-IR v1.0 codegen stub (Phase 3) profile=v10 target=python\n",
        _ => "#![forbid(unsafe_code)]\n// Prism-IR v1.0 codegen stub (Phase 3) profile=v10 target=rust\n",
    };
    let src_hash = crate::sha256::sha256_hex(source.as_bytes());
    let body_hash = crate::sha256::sha256_hex(head.as_bytes());
    let manifest = format!(
        "{{\"schema_version\":\"1.1\",\"compiler_version\":\"{}\",\"profile\":\"{}\",\"target\":\"{}\",\"source_sha256\":\"{}\",\"rust_sha256\":\"{}\",\"libraries\":[],\"functions\":[],\"test_count\":{}}}",
        crate::COMPILER_VERSION, profile.as_str(), target.as_str(), src_hash, body_hash, tests
    );
    let _ = functions;
    (head.to_string(), manifest, src_hash, body_hash)
}

pub(crate) fn run_check(o: &Opts) -> i32 {
    let p = o.profile.unwrap_or(Profile::V09);
    let file = o.file.as_deref().unwrap_or("");
    let src = match read_source(file) {
        Ok(s) => s,
        Err(c) => return c,
    };
    if p.is_v09() {
        return match crate::check_source_with_mode(
            &src,
            o.lib_dir.as_deref(),
            o.mode.unwrap_or_default(),
        ) {
            Ok(f) => {
                println!("{}", check_ok_json(f));
                0
            }
            Err(e) => {
                println!("{}", error_json(&e));
                1
            }
        };
    }
    let checked = crate::v10::check::check_source(p, &src, o.lib_dir.as_deref());
    if checked.diagnostics.is_empty() {
        println!("{}", check_ok_json(checked.functions));
        0
    } else {
        println!("{}", error_json(&checked.diagnostics));
        1
    }
}

pub(crate) fn run_build(o: &Opts) -> i32 {
    let p = o.profile.unwrap_or(Profile::V09);
    let target = match check_target(p, o.target) {
        Ok(t) => t.unwrap(),
        Err(c) => return c,
    };
    let file = o.file.as_deref().unwrap_or("");
    let src = match read_source(file) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let out_path = o.out.as_deref().unwrap_or("out.rs");
    let man_path = format!("{}.manifest.json", out_path);
    if p.is_v09() {
        let backend = if target == Target::Python {
            Backend::Python
        } else {
            Backend::Rust
        };
        let compiled = match crate::compile_source_with_target(
            &src,
            o.lib_dir.as_deref(),
            o.mode.unwrap_or_default(),
            backend,
        ) {
            Ok(c) => c,
            Err(e) => {
                println!("{}", error_json(&e));
                return 1;
            }
        };
        let ob = PathBuf::from(out_path);
        let mb = PathBuf::from(&man_path);
        if let Err(d) = backup::write_outputs_code(
            &[
                (&ob, compiled.rust.as_bytes()),
                (&mb, compiled.manifest.as_bytes()),
            ],
            o.force,
            "E_IO",
        ) {
            println!("{}", error_json(&[d]));
            return 2;
        }
        println!("{}", build_ok_json(out_path, &man_path, compiled.functions));
        return 0;
    }
    let checked = crate::v10::check::check_source(p, &src, o.lib_dir.as_deref());
    if !checked.diagnostics.is_empty() {
        println!("{}", error_json(&checked.diagnostics));
        return 1;
    }
    let (stub, manifest, _, _) = build_stub(p, target, &src, checked.functions, checked.tests);
    let ob = PathBuf::from(out_path);
    let mb = PathBuf::from(&man_path);
    if let Err(d) = backup::write_outputs_code(
        &[(&ob, stub.as_bytes()), (&mb, manifest.as_bytes())],
        o.force,
        "E_IO",
    ) {
        println!("{}", error_json(&[d]));
        return 2;
    }
    println!("{}", build_ok_json(out_path, &man_path, checked.functions));
    0
}

pub(crate) fn run_explain(o: &Opts) -> i32 {
    let p = o.profile.unwrap_or(Profile::V09);
    let file = o.file.as_deref().unwrap_or("");
    let src = match read_source(file) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let report = if p.is_v09() {
        crate::explain::explain_source_with_mode(
            &src,
            o.lib_dir.as_deref(),
            o.mode.unwrap_or_default(),
        )
    } else {
        crate::v10::check::explain_source(p, &src, o.lib_dir.as_deref())
    };
    let fmt = if o.json {
        "json"
    } else {
        o.format.as_deref().unwrap_or("markdown")
    };
    let text = if fmt == "json" {
        crate::explain::render_json(&report)
    } else {
        crate::explain::render_markdown(&report)
    };
    if let Some(path) = &o.out {
        let target = PathBuf::from(path);
        if let Err(d) =
            backup::write_outputs_code(&[(&target, text.as_bytes())], o.force, "E_IO_WRITE")
        {
            println!("{}", error_json(&[d]));
            return 2;
        }
    } else {
        print!("{}", text);
    }
    if report.ok {
        0
    } else {
        1
    }
}

pub(crate) fn run_emit_gbnf(o: &Opts) -> i32 {
    let Some(p) = o.profile else {
        return usage("E_USAGE", "Missing --profile", "--profile");
    };
    match crate::gbnf::grammar_for(p.as_str()) {
        Some(g) => {
            print!("{}", g);
            0
        }
        None => usage("E_USAGE", "Unknown GBNF profile", "--profile"),
    }
}
