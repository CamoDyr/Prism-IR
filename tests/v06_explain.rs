//! Integration tests for deterministic `prism explain` and `prism audit --trace` reports.

mod common;

use std::fs;

use common::{prism, root, tmp_path, write_tmp};

const SOURCE: &str = r#"
(fn pure_guard ((x u32)) -> u32
  (cap none)
  (pre true)
  (post (and (>= x 0) (>= result 0)))
  (example (x 5) => 6)
  (+ x 1))

(fn clamp_i64 ((x i64)) -> i64
  (cap none)
  (pre (> x 0))
  (post (>= result 0))
  (example (x 1) => 1)
  x)

(fn io_note ((p str)) -> str
  (cap fs_read)
  (pre true)
  (post true)
  (example (p "notes/out.txt") => "hello")
  (read-file p))
"#;

#[test]
fn v06_explain_markdown_and_json_are_deterministic_and_complete() {
    let src = write_tmp("v06_explain_ok.prism", SOURCE);
    let path = src.to_str().unwrap();
    let (code, md) = prism(&["explain", path]);
    assert_eq!(code, Some(0), "{}", md);
    assert!(md.contains("# Prism-IR Verification Report"));
    assert!(md.contains("Requested capabilities"));
    assert!(md.contains("`none`") && md.contains("`fs_read`"));
    assert!(md.contains("Contract verification (pre / post)"));
    assert!(md.contains("**STATIC_PROVEN**"));
    assert!(md.contains("**RUNTIME_CHECKED**"));
    assert!(md.contains("Trace of all 22 safety rules"));
    for i in 1..=22 {
        let id = format!("R{:02}", i);
        assert!(md.contains(&format!("| {} |", id)), "missing {}", id);
    }
    assert!(md.contains("100_000"));
    assert!(md.contains("`64`"));
    assert!(md.contains("1_048_576"));
    assert!(md.contains("5_242_880"));
    assert!(md.contains("E_TAINT_PATH"));

    let (c1, j1) = prism(&["explain", path, "--format", "json"]);
    let (c2, j2) = prism(&["explain", path, "--json"]);
    let (c3, j3) = prism(&["audit", "--trace", path, "--format", "json"]);
    assert_eq!(c1, Some(0));
    assert_eq!((c2, c3), (Some(0), Some(0)));
    assert_eq!(j1, j2);
    assert_eq!(j1, j3);
    assert!(j1.starts_with("{\n  \"schema\": \"prism.explain/1\""));
    assert!(j1.contains("\"status\": \"ok\""));
    assert!(j1.contains("\"source_sha256\": \""));
    assert_eq!(j1.matches("\"id\":\"R").count(), 22, "must list 22 rules");
    assert!(j1.contains("\"function\":\"pure_guard\""));
    assert!(j1.contains("\"kind\":\"pre\""));
    assert!(j1.contains("\"static_proven\":true"));
    assert!(j1.contains("\"static_proven\":false"));
    assert!(j1.contains("\"actual_io\":\"read-file\""));

    let out_path = tmp_path("v06_explain_report.json");
    let _ = fs::remove_file(&out_path);
    let out_str = out_path.to_str().unwrap();
    let (c4, stdout4) = prism(&["explain", path, "--format", "json", "--out", out_str]);
    assert_eq!(c4, Some(0));
    assert!(stdout4.is_empty());
    assert_eq!(fs::read_to_string(&out_path).unwrap(), j1);
}

#[test]
fn v06_explain_handles_lel_libraries_and_io_capabilities() {
    let (code, out) = prism(&[
        "explain",
        "fixtures/v04/lel_ok.prism",
        "--lib-dir",
        "stdlib",
        "--format",
        "json",
    ]);
    assert_eq!(code, Some(0), "{}", out);
    assert!(out.contains("\"module\":\"math\""));
    assert!(out.contains("\"module\":\"finance\""));
    assert!(out.contains("\"module\":\"visual\""));
    assert!(out.contains("\"function\":\"report_write\""));
    assert!(out.contains("\"declared\":\"fs_write\""));
    assert!(out.contains("\"actual_io\":\"write-file\""));
    assert_eq!(out.matches("\"id\":\"R").count(), 22);
}

#[test]
fn v06_explain_error_report_and_cli_usage() {
    let bad = write_tmp(
        "v06_explain_bad.prism",
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) unknown)",
    );
    let (code, out) = prism(&["explain", bad.to_str().unwrap(), "--format", "json"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"status\": \"error\""));
    assert!(out.contains("E_UNBOUND"));
    assert_eq!(out.matches("\"id\":\"R").count(), 22);
    assert!(out.contains("\"status\":\"blocked\""));

    let (code, out) = prism(&["audit", "examples/accuracy.prism"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["explain"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["explain", "examples/accuracy.prism", "--format", "yaml"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["explain", "missing-file-v06.prism"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"code\":\"E_IO\""));

    let src = write_tmp(
        "v06_explain_err_taint.prism",
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file (read-file "notes/out.txt") "x"))"#,
    );
    let (code, out) = prism(&["explain", src.to_str().unwrap()]);
    assert_eq!(code, Some(1));
    assert!(out.contains("E_TAINT_PATH"));
    let (code, j) = prism(&["explain", src.to_str().unwrap(), "--format", "json"]);
    assert_eq!(code, Some(1));
    assert!(j.contains("\"code\":\"E_TAINT_PATH\""));
}

#[test]
fn v06_explain_trace_works_on_stdlib_example_without_breaking_check() {
    let example = root().join("examples/accuracy.prism");
    let (code, out) = prism(&["explain", example.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{}", out);
    assert!(out.contains("`accuracy`"));
    let (code, check_out) = prism(&["check", example.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(check_out.trim(), "{\"status\":\"ok\",\"functions\":1}");
}
