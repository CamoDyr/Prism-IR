//! Integration tests for Prism-IR v0.4 LEL libraries, catalog, and path security.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{prism, root, tmp_path};
use prism::diagnostics::Diagnostic;

fn codes_with_lib(src: &str, dir: &Path) -> Vec<Diagnostic> {
    match prism::compile_source_with_lib_dir(src, dir) {
        Ok(_) => panic!("expected error for:\n{}", src),
        Err(e) => e,
    }
}

fn assert_code_with_lib(src: &str, dir: &Path, code: &str) {
    let errs = codes_with_lib(src, dir);
    assert!(
        errs.iter().any(|e| e.code == code),
        "expected {} in {:?}",
        code,
        errs.iter().map(|e| &e.code).collect::<Vec<_>>()
    );
}

fn compile_and_run(name: &str, c: &prism::Compiled) {
    let rs = tmp_path(&format!("{}.rs", name));
    let exe = tmp_path(&format!("{}_tests.exe", name));
    fs::write(&rs, &c.rust).unwrap();
    let build = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        build.status.success(),
        "rustc failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe)
        .current_dir(root())
        .output()
        .expect("run generated tests");
    assert!(
        run.status.success(),
        "tests failed: {}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn v04_lel_builds_runs_and_manifest_hashes_libraries() {
    let stdlib = root().join("stdlib");
    let src = fs::read_to_string(root().join("fixtures/v04/lel_ok.prism")).unwrap();
    let c = prism::compile_source_with_lib_dir(&src, &stdlib).expect("LEL fixture compiles");
    assert!(c.rust.starts_with("#![forbid(unsafe_code)]\n"));
    assert!(!c.rust.contains("unsafe {"));
    assert!(!c.rust.contains("std::process"));
    assert!(!c.rust.contains("std::net"));
    assert!(c.rust.contains("mod math {"));
    assert!(c.rust.contains("mod finance {"));
    assert!(c.rust.contains("mod visual {"));
    assert!(c.rust.contains("crate::finance::tax_total("));
    assert!(c.rust.contains("crate::math::percent_i64("));
    assert!(c.manifest.contains("\"schema_version\":\"1.1\""));
    assert!(c.manifest.contains("\"compiler_version\":\"1.0.0\""));
    for name in ["math.prism", "finance.prism", "visual.prism"] {
        let bytes = fs::read(stdlib.join(name)).unwrap();
        let hash = prism::sha256::sha256_hex(&bytes);
        assert!(c.manifest.contains(&format!("\"file\":\"{}\"", name)));
        assert!(c.manifest.contains(&format!("\"sha256\":\"{}\"", hash)));
    }
    assert!(c.test_count > 20);
    compile_and_run("it_v04_lel_ok", &c);
}

#[test]
fn v04_catalog_default_and_compact_are_token_efficient() {
    let stdlib = root().join("stdlib");
    let full = prism::catalog::catalog(&stdlib, false).expect("catalog");
    let compact = prism::catalog::catalog(&stdlib, true).expect("compact catalog");
    for text in [&full, &compact] {
        for token in [
            "math",
            "finance",
            "visual",
            "clamp_i64",
            "tax_total",
            "report_write",
        ] {
            assert!(text.contains(token), "catalog missing {}", token);
        }
    }
    assert!(full.contains("[math]"));
    assert!(full.contains("fn clamp_i64("));
    assert!(compact.starts_with("finance: "));
    assert!(compact.len() < full.len());
    let (code, out) = prism(&["catalog", "--lib-dir", "stdlib", "--compact"]);
    assert_eq!(code, Some(0), "{}", out);
    assert!(out.starts_with("finance: "));
    let (code, out) = prism(&["catalog"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
}

#[test]
fn v04_import_paths_and_export_rules_are_enforced() {
    let stdlib = root().join("stdlib");
    let libs = root().join("fixtures/v04/libs");
    let body = "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)";
    // Missing --lib-dir with use.
    let use_src = "(use \"math\" (clamp_i64))\n(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 1) (call clamp_i64 x 0 2))";
    let errs = prism::compile_source(use_src).unwrap_err();
    assert!(errs.iter().any(|e| e.code == "E_LIB_IO"), "{:?}", errs);
    let with_body = |use_form: &str| format!("{}\n{}", use_form, body);
    assert_code_with_lib(&with_body("(use \"../evil\" (f))"), &stdlib, "E_IMPORT");
    assert_code_with_lib(&with_body("(use \"missing_lib\" (f))"), &stdlib, "E_LIB_IO");
    assert_code_with_lib(&with_body("(use \"math\" (nope))"), &stdlib, "E_IMPORT");
    assert_code_with_lib(&with_body("(use \"privlib\" (secret))"), &libs, "E_IMPORT");
    assert_code_with_lib(
        &with_body("(use \"math\" (min_i64 as m) (max_i64 as m))"),
        &stdlib,
        "E_IMPORT",
    );
    assert_code_with_lib(
        "(use \"math\" (clamp_i64 as f))\n(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 1) (call f x 0 2))",
        &stdlib,
        "E_IMPORT",
    );
    assert_code_with_lib(&with_body("(use \"x\" (f))"), &stdlib, "E_LIB_IO");
}

#[test]
fn v04_cross_module_caps_loops_and_cycles_are_checked() {
    let stdlib = root().join("stdlib");
    let libs = root().join("fixtures/v04/libs");
    let cap_src = "(use \"visual\" (report_write))\n(fn f ((p str)) -> bool (cap none) (pre true) (post true) (example (p \"a.txt\") => true) (call report_write 0 10 p))";
    assert_code_with_lib(cap_src, &stdlib, "E_CAP_DENIED");
    let loop_src = "(use \"looper\" (total_loop))\n(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 2) => 2) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc (call total_loop i))))";
    assert_code_with_lib(loop_src, &libs, "E_LOOP_BOUND");
    let cycle_src = "(use \"ca\" (fa))\n(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call fa x))";
    assert_code_with_lib(cycle_src, &libs, "E_CALL_CYCLE");
    let ok_tax = "(use \"finance\" (tax_total))\n(fn f ((a i64) (r i64)) -> i64 (cap none) (pre true) (post true) (example (a 1000) (r 825) => 1082) (call tax_total a r))";
    let c = prism::compile_source_with_lib_dir(ok_tax, &stdlib).expect("tax import works");
    compile_and_run("it_v04_import_tax", &c);
}

#[test]
fn v04_private_helper_and_alias_calls_work() {
    let libs = root().join("fixtures/v04/libs");
    let src = "(use \"privlib\" (public_fn as pubf))\n(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call pubf x))";
    let c = prism::compile_source_with_lib_dir(src, &libs).expect("private helper call ok");
    assert!(c.rust.contains("crate::privlib::public_fn(x, fuel)"));
    compile_and_run("it_v04_privlib", &c);
}

#[cfg(windows)]
fn make_symlink(link: &Path, target: &Path) -> bool {
    std::os::windows::fs::symlink_file(target, link).is_ok()
}
#[cfg(unix)]
fn make_symlink(link: &Path, target: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[test]
fn v04_symlink_escape_is_rejected_when_supported() {
    let base = tmp_path("v04_symlink");
    let libs = base.join("libs");
    let outside = base.join("outside");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&libs).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let target: PathBuf = outside.join("evil.prism");
    fs::write(
        &target,
        "(lib evil (export f))\n(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)\n",
    )
    .unwrap();
    if !make_symlink(&libs.join("evil.prism"), &target) {
        return;
    }
    let src = "(use \"evil\" (f))\n(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (call f))";
    let errs = match prism::compile_source_with_lib_dir(src, &libs) {
        Ok(_) => panic!("expected symlink escape rejection"),
        Err(e) => e,
    };
    assert!(
        errs.iter()
            .any(|e| e.code == "E_IMPORT" || e.code == "E_LIB_IO"),
        "{:?}",
        errs.iter().map(|e| &e.code).collect::<Vec<_>>()
    );
}
