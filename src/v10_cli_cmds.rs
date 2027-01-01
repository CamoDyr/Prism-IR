//! Command implementations for the v1.0 CLI.

use std::fs;
use std::path::{Path, PathBuf};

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
        let reserved = match backup::reserved_inputs(Path::new(file), o.lib_dir.as_deref()) {
            Ok(v) => v,
            Err(d) => {
                println!("{}", error_json(&[d]));
                return 2;
            }
        };
        if let Err(d) = backup::write_outputs_code_reserved(
            &[
                (&ob, compiled.rust.as_bytes()),
                (&mb, compiled.manifest.as_bytes()),
            ],
            &reserved,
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
    let code = if target == Target::Python {
        crate::v10::cg::py::generate(&checked.module)
    } else {
        crate::v10::cg::rust::generate(p, &checked.module)
    };
    let manifest = crate::manifest::build_v10_manifest(
        (p.as_str(), target.as_str()),
        &src,
        &code,
        &checked.module,
        &checked.origins,
        &checked.libraries,
        checked.tests,
    );
    let ob = PathBuf::from(out_path);
    let mb = PathBuf::from(&man_path);
    let reserved = match backup::reserved_inputs(Path::new(file), o.lib_dir.as_deref()) {
        Ok(v) => v,
        Err(d) => {
            println!("{}", error_json(&[d]));
            return 2;
        }
    };
    if let Err(d) = backup::write_outputs_code_reserved(
        &[(&ob, code.as_bytes()), (&mb, manifest.as_bytes())],
        &reserved,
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
    let target = match check_target(p, o.target) {
        Ok(t) => t.unwrap(),
        Err(c) => return c,
    };
    if p.is_v09() && target == Target::Python {
        return usage(
            "E_PROFILE_TARGET",
            "explain --target python requires --profile v10",
            "--target",
        );
    }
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
        crate::v10::check::explain_source_with_target(
            p,
            &src,
            o.lib_dir.as_deref(),
            target.as_str(),
        )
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
        let reserved = match backup::reserved_inputs(Path::new(file), o.lib_dir.as_deref()) {
            Ok(v) => v,
            Err(d) => {
                println!("{}", error_json(&[d]));
                return 2;
            }
        };
        if let Err(d) = backup::write_outputs_code_reserved(
            &[(&target, text.as_bytes())],
            &reserved,
            o.force,
            "E_IO_WRITE",
        ) {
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
