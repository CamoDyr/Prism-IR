//! Integration tests for Prism-IR v0.5 actionable diagnostics (no grammar change).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{prism, root, tmp_path};
use prism::diagnostics::{DiagMode, Diagnostic};

fn compile_err(src: &str, lib_dir: &Path) -> Vec<Diagnostic> {
    match prism::compile_source_with_lib_dir(src, lib_dir) {
        Ok(_) => panic!("expected compile error for source:\n{}", src),
        Err(errs) => errs,
    }
}

fn find<'a>(errs: &'a [Diagnostic], code: &str) -> &'a Diagnostic {
    errs.iter().find(|e| e.code == code).unwrap_or_else(|| {
        panic!(
            "missing {} in {:?}",
            code,
            errs.iter().map(|e| &e.code).collect::<Vec<_>>()
        )
    })
}

#[test]
fn v05_import_hints_point_to_exporting_library() {
    let stdlib = root().join("stdlib");
    let src = "(use \"visual\" (round_bps))\n\
(fn f ((a i64) (b i64)) -> i64 (cap none) (pre true) (post true) (example (a 10) (b 2) => 5) (call round_bps a b))";
    let errs = compile_err(src, &stdlib);
    let d = find(&errs, "E_IMPORT");
    assert!(d.hint.contains("finance"), "hint: {}", d.hint);
    assert!(
        d.hint.contains("(use \"finance\" (round_bps))"),
        "hint: {}",
        d.hint
    );
    assert!(
        d.hint.contains("round_bps(i64, i64) -> i64"),
        "hint: {}",
        d.hint
    );
}

#[test]
fn v05_import_hints_suggest_close_spelling_in_target_library() {
    let stdlib = root().join("stdlib");
    let src = "(use \"math\" (clmap_i64))\n\
(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 1) (call clmap_i64 x 0 2))";
    let errs = compile_err(src, &stdlib);
    let d = find(&errs, "E_IMPORT");
    assert!(d.hint.contains("clamp_i64"), "hint: {}", d.hint);
    assert!(d.hint.contains("edit distance"), "hint: {}", d.hint);
}

#[test]
fn v05_to_f64_misuse_mentions_builtin_form_only() {
    let stdlib = root().join("stdlib");
    let import_src = "(use \"math\" (to_f64))\n\
(fn f ((x i64)) -> f64 (cap none) (pre true) (post true) (example (x 1) => 1.0) (to-f64 x))";
    let errs = compile_err(import_src, &stdlib);
    let d = find(&errs, "E_IMPORT");
    assert!(d.hint.contains("(to-f64 x)"), "hint: {}", d.hint);
    assert!(d.hint.contains("built-in"), "hint: {}", d.hint);
    assert!(
        !d.hint.contains("to-i64") && !d.hint.contains("to_i64"),
        "hint: {}",
        d.hint
    );

    let call_src = "(fn f ((x i64)) -> f64 (cap none) (pre true) (post true) (example (x 1) => 1.0) (call to_f64 x))";
    let errs = compile_err(call_src, &stdlib);
    let d = find(&errs, "E_UNKNOWN_FN");
    assert!(d.hint.contains("(to-f64 x)"), "hint: {}", d.hint);
    assert!(
        !d.hint.contains("to-i64") && !d.hint.contains("to_i64"),
        "hint: {}",
        d.hint
    );

    let form = "(fn f ((x i64)) -> f64 (cap none) (pre true) (post true) (example (x 1) => 1.0) (to_f64 x))";
    let errs = compile_err(form, &stdlib);
    let d = find(&errs, "E_UNKNOWN_FORM");
    assert!(d.hint.contains("(to-f64 x)"), "hint: {}", d.hint);
    assert!(
        !d.hint.contains("to-i64") && !d.hint.contains("to_i64"),
        "hint: {}",
        d.hint
    );
}

#[test]
fn v05_unknown_call_hints_import_or_spelling() {
    let stdlib = root().join("stdlib");
    let src = "(fn f ((a i64) (b i64)) -> i64 (cap none) (pre true) (post true) (example (a 10) (b 2) => 5) (call round_bps a b))";
    let errs = compile_err(src, &stdlib);
    let d = find(&errs, "E_UNKNOWN_FN");
    assert!(d.hint.contains("finance"), "hint: {}", d.hint);
    assert!(
        d.hint.contains("(use \"finance\" (round_bps))"),
        "hint: {}",
        d.hint
    );

    let typo_src =
        "(fn helper ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)\n\
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call helpr x))";
    let errs = compile_err(typo_src, &stdlib);
    let d = find(&errs, "E_UNKNOWN_FN");
    assert!(d.hint.contains("helper"), "hint: {}", d.hint);
}

#[test]
fn v05_type_and_arity_hints_show_signatures_and_alternatives() {
    let stdlib = root().join("stdlib");
    let mismatch = "(use \"visual\" (progress_pct))\n\
(fn f ((a i64) (b i64)) -> u32 (cap none) (pre true) (post true) (example (a 1) (b 2) => 50) (call progress_pct a b))";
    let errs = compile_err(mismatch, &stdlib);
    let d = find(&errs, "E_TYPE");
    assert!(
        d.hint.contains("progress_pct(u32, u32) -> u32 [cap none]"),
        "hint: {}",
        d.hint
    );
    assert!(
        d.hint.contains("no implicit numeric conversions"),
        "hint: {}",
        d.hint
    );
    assert!(
        d.hint.contains("percent_i64(i64, i64) -> i64"),
        "hint: {}",
        d.hint
    );

    let arity = "(use \"visual\" (progress_pct))\n\
(fn f ((a u32)) -> u32 (cap none) (pre true) (post true) (example (a 1) => 1) (call progress_pct a))";
    let errs = compile_err(arity, &stdlib);
    let d = find(&errs, "E_CALL_ARITY");
    assert!(
        d.hint.contains("progress_pct(u32, u32) -> u32 [cap none]"),
        "hint: {}",
        d.hint
    );
    assert!(d.hint.contains("exactly one argument"), "hint: {}", d.hint);
}

fn broken_lib_dir() -> PathBuf {
    let dir = tmp_path(&format!("v05_libs_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("math.prism"),
        "(lib math (export f))\n(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 1) x)\n",
    )
    .unwrap();
    fs::write(dir.join("broken.prism"), "(((( this is not prism").unwrap();
    dir
}

#[test]
fn v05_broken_index_entries_fall_back_without_panicking() {
    let libs = broken_lib_dir();
    let import_src = "(use \"math\" (nope))\n\
(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)";
    let errs = compile_err(import_src, &libs);
    let d = find(&errs, "E_IMPORT");
    assert!(
        d.hint.contains("prism catalog --lib-dir"),
        "hint: {}",
        d.hint
    );

    let call_src =
        "(fn f () -> i64 (cap none) (pre true) (post true) (example => 1) (call nope 1))";
    let errs = compile_err(call_src, &libs);
    let d = find(&errs, "E_UNKNOWN_FN");
    assert!(d.hint.contains("Define the callee"), "hint: {}", d.hint);

    let missing = tmp_path(&format!("v05_missing_{}", std::process::id()));
    let _ = fs::remove_dir_all(&missing);
    let errs = compile_err(
        "(use \"math\" (f))\n(fn g () -> u32 (cap none) (pre true) (post true) (example => 1) 1)",
        &missing,
    );
    assert!(errs.iter().any(|e| e.code == "E_LIB_IO"), "{:?}", errs);
}

#[test]
fn v05_compact_mode_emits_short_canonical_hints() {
    let stdlib = root().join("stdlib");
    let src = "(use \"visual\" (round_bps))\n\
(fn f ((a i64) (b i64)) -> i64 (cap none) (pre true) (post true) (example (a 10) (b 2) => 5) (call round_bps a b))";
    let errs = prism::compile_source_with_mode(src, Some(&stdlib), DiagMode::Compact).unwrap_err();
    let d = find(&errs, "E_IMPORT");
    assert_eq!(
        d.hint,
        "'round_bps' is not in \"visual\": use (use \"finance\" (round_bps)); round_bps(i64, i64) -> i64 [cap none]"
    );

    let typo = "(use \"math\" (clmap_i64))\n\
(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 1) (call clmap_i64 x 0 2))";
    let errs = prism::compile_source_with_mode(typo, Some(&stdlib), DiagMode::Compact).unwrap_err();
    let d = find(&errs, "E_IMPORT");
    assert_eq!(
        d.hint,
        "did you mean 'clamp_i64'? use (use \"math\" (clamp_i64)); clamp_i64(i64, i64, i64) -> i64 [cap none]"
    );
    assert!(!d.hint.contains("edit distance"));

    let mismatch = "(use \"visual\" (progress_pct))\n\
(fn f ((a i64) (b i64)) -> u32 (cap none) (pre true) (post true) (example (a 1) (b 2) => 50) (call progress_pct a b))";
    let errs =
        prism::compile_source_with_mode(mismatch, Some(&stdlib), DiagMode::Compact).unwrap_err();
    let d = find(&errs, "E_TYPE");
    assert!(d.hint.starts_with("progress_pct(u32, u32) -> u32 [cap none]; arg 1 is i64, expected u32 (no implicit conversion); try "), "hint: {}", d.hint);
    assert!(
        d.hint
            .contains("percent_i64(i64, i64) -> i64 [cap none] (math)"),
        "hint: {}",
        d.hint
    );
    assert!(!d.hint.contains("edit distance"));
    assert!(!d.hint.contains("Prism-IR has no implicit"));

    let arity = "(use \"visual\" (progress_pct))\n\
(fn f ((a u32)) -> u32 (cap none) (pre true) (post true) (example (a 1) => 1) (call progress_pct a))";
    let errs =
        prism::compile_source_with_mode(arity, Some(&stdlib), DiagMode::Compact).unwrap_err();
    let d = find(&errs, "E_CALL_ARITY");
    assert_eq!(
        d.hint,
        "progress_pct(u32, u32) -> u32 [cap none]; expects 2 args, got 1"
    );
    assert!(!d.hint.contains("Pass exactly one argument"));

    let unknown = "(fn f ((a i64) (b i64)) -> i64 (cap none) (pre true) (post true) (example (a 10) (b 2) => 5) (call round_bps a b))";
    let errs =
        prism::compile_source_with_mode(unknown, Some(&stdlib), DiagMode::Compact).unwrap_err();
    let d = find(&errs, "E_UNKNOWN_FN");
    assert_eq!(
        d.hint,
        "use (use \"finance\" (round_bps)); round_bps(i64, i64) -> i64 [cap none]"
    );
}

#[test]
fn v05_cli_diag_mode_flag_switches_hint_style() {
    let path = tmp_path(&format!("v05_cli_diag_{}.prism", std::process::id()));
    fs::write(
        &path,
        "(use \"visual\" (round_bps))\n(fn f ((a i64) (b i64)) -> i64 (cap none) (pre true) (post true) (example (a 10) (b 2) => 5) (call round_bps a b))",
    )
    .unwrap();
    let p = path.to_str().unwrap();
    let (code, out) = prism(&["check", p, "--lib-dir", "stdlib", "--diag-mode", "compact"]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(
        out.contains("use (use \\\"finance\\\" (round_bps))"),
        "{}",
        out
    );
    assert!(!out.contains("edit distance"), "{}", out);
    let (code, out) = prism(&["check", p, "--lib-dir", "stdlib", "--diag-mode", "full"]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(out.contains("is not in library 'visual'"), "{}", out);
    let (code, out) = prism(&["check", p, "--lib-dir", "stdlib"]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(out.contains("is not in library 'visual'"), "{}", out);
    let (code, out) = prism(&["check", p, "--diag-mode", "bogus"]);
    assert_eq!(code, Some(2), "{}", out);
    assert!(out.contains("E_USAGE"), "{}", out);
    let (code, out) = prism(&["check", p, "--diag-mode"]);
    assert_eq!(code, Some(2), "{}", out);
    assert!(out.contains("E_USAGE"), "{}", out);
}
