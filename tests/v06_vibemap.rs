//! Integration tests for the VibeMap Native MVP (`prism map`).

mod common;

use std::fs;

use common::{prism, tmp_path, write_tmp};

const MAP_SRC: &str = r#"
(fn inc ((x u32)) -> u32
  (cap none) (pre true) (post (>= result x)) (example (x 1) => 2)
  (+ x 1))

(fn bump_twice ((x u32)) -> u32
  (cap none) (pre true) (post true) (example (x 1) => 3)
  (let ((a u32 (call inc x))) (call inc a)))

(fn note ((p str)) -> str
  (cap fs_read) (pre true) (post true) (example (p "notes/out.txt") => "hi")
  (read-file p))

(fn save ((p str)) -> bool
  (cap fs_write) (pre true) (post true) (example (p "notes/out.txt") => true)
  (write-file p (call note p)))
"#;

#[test]
fn v06_map_json_is_deterministic_and_models_calls_caps_loops_io() {
    let src = write_tmp("v06_map_src.prism", MAP_SRC);
    let path = src.to_str().unwrap();
    let (c1, j1) = prism(&["map", path, "--format", "json"]);
    let (c2, j2) = prism(&["map", path, "--format", "json"]);
    assert_eq!((c1, c2), (Some(0), Some(0)), "{}", j1);
    assert_eq!(j1, j2, "map json must be deterministic");
    assert!(j1.contains("\"schema\": \"prism.map/1\""));
    assert!(j1.contains("\"generator\": \"VibeMap Native MVP\""));
    assert!(j1.contains("\"source_sha256\": \""));
    assert!(j1.contains("\"modules\": 1"));
    assert!(j1.contains("\"functions\": 4"));
    assert!(j1.contains("\"edges\": 2"));
    assert!(j1.contains("\"call_sites\": 3"));
    assert!(j1.contains("\"by_capability\": {\"none\": 2, \"fs_read\": 1, \"fs_write\": 1}"));
    assert!(j1.contains("\"id\":\"main::bump_twice\""));
    assert!(j1.contains("\"calls\":[\"main::inc\"]"));
    assert!(j1.contains("\"callers\":[\"main::bump_twice\"]"));
    assert!(j1.contains("\"callers\":[\"main::save\"]"));
    assert!(j1.contains("\"io_forms\":[\"read-file\"]"));
    assert!(j1.contains("\"io_forms\":[\"write-file\"]"));
    assert!(j1.contains("\"from\":\"main::save\",\"to\":\"main::note\""));
    assert!(j1.contains("\"from\":\"main::bump_twice\",\"to\":\"main::inc\",\"line\":"));
}

#[test]
fn v06_map_json_resolves_lel_cross_module_calls_and_loops() {
    let (code, out) = prism(&[
        "map",
        "fixtures/v04/lel_ok.prism",
        "--lib-dir",
        "stdlib",
        "--format",
        "json",
    ]);
    assert_eq!(code, Some(0), "{}", out);
    for needle in [
        "\"name\":\"main\"",
        "\"name\":\"finance\",\"kind\":\"library\"",
        "\"name\":\"math\",\"kind\":\"library\"",
        "\"name\":\"visual\",\"kind\":\"library\"",
        "\"id\":\"main::write_report\"",
        "\"calls\":[\"visual::report_write\"]",
        "\"id\":\"finance::tax_total\"",
        "\"from\":\"main::weighted_tax\",\"to\":\"finance::tax_total\"",
        "\"from\":\"main::rounded_rate\",\"to\":\"finance::round_bps\"",
        "\"from\":\"main::rate_percent\",\"to\":\"math::percent_i64\"",
        "\"has_loop\":true",
        "\"io_forms\":[\"write-file\"]",
        "\"exported\":true",
    ] {
        assert!(out.contains(needle), "missing {} in map json", needle);
    }
    let (code, bad) = prism(&["map", "fixtures/v04/lel_ok.prism", "--format", "json"]);
    assert_eq!(code, Some(1));
    assert!(bad.contains("\"code\":\"E_LIB_IO\""));
}

#[test]
fn v06_map_mermaid_outputs_stable_flowchart() {
    let (c1, m1) = prism(&[
        "map",
        "fixtures/v04/lel_ok.prism",
        "--lib-dir",
        "stdlib",
        "--format",
        "mermaid",
    ]);
    let (c2, m2) = prism(&[
        "map",
        "fixtures/v04/lel_ok.prism",
        "--lib-dir",
        "stdlib",
        "--format",
        "mermaid",
    ]);
    assert_eq!((c1, c2), (Some(0), Some(0)));
    assert_eq!(m1, m2);
    assert!(m1.starts_with("flowchart LR\n"));
    assert!(m1.contains("Prism-IR VibeMap Native MVP"));
    assert!(m1.contains("subgraph mod_0[\"main (main)\"]"));
    assert!(m1.contains("subgraph mod_3[\"visual (library)\"]"));
    assert!(m1.contains("weighted_tax : none -> i64 [loop]"));
    assert!(m1.contains("report_write : fs_write -> bool [io: write-file]"));
    assert!(m1.contains(" --> "));
    assert!(m1.contains("classDef cap_fs_write"));
    assert!(m1.contains("classDef cap_fs_read"));
    assert!(m1.contains("classDef cap_none"));
}

#[test]
fn v06_map_html_is_self_contained_and_out_writes_same_bytes() {
    let (code, html) = prism(&["map", "examples/accuracy.prism"]);
    assert_eq!(code, Some(0), "{}", html);
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<title>Prism-IR · VibeMap Native</title>"));
    assert!(html.contains("const PRISM_MAP = {"));
    assert!(html.contains("\"schema\": \"prism.map/1\""));
    assert!(html.contains("accuracy"));
    assert!(html.contains("<svg"));
    assert!(html.contains("id=\"map\""));
    assert!(html.contains("function buildMap()"));
    assert!(!html.contains("__DATA__"));
    assert!(!html.contains("http://"));
    assert!(!html.contains("https://"));
    assert!(!html.contains("<script src="));
    assert!(!html.contains("cdn."));
    let (_, html2) = prism(&["map", "examples/accuracy.prism", "--format", "html"]);
    assert_eq!(html, html2, "default format is html and deterministic");

    let out = tmp_path("v06_vibemap.html");
    let _ = fs::remove_file(&out);
    let out_str = out.to_str().unwrap();
    let (code, stdout) = prism(&[
        "map",
        "examples/accuracy.prism",
        "--format",
        "html",
        "--out",
        out_str,
    ]);
    assert_eq!(code, Some(0));
    assert!(stdout.is_empty());
    assert_eq!(fs::read_to_string(&out).unwrap(), html);

    let (code, lel_html) = prism(&["map", "fixtures/v04/lel_ok.prism", "--lib-dir", "stdlib"]);
    assert_eq!(code, Some(0));
    assert!(lel_html.contains("finance::tax_total"));
    assert!(lel_html.contains("VibeMap Native"));
}

#[test]
fn v06_map_cli_errors_follow_json_contracts() {
    let (code, out) = prism(&["map"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["map", "examples/accuracy.prism", "--format"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["map", "examples/accuracy.prism", "--format", "svg"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["map", "examples/accuracy.prism", "--bogus"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_USAGE\""));
    let (code, out) = prism(&["map", "definitely-missing-v06.prism"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"code\":\"E_IO\""));
    let bad = write_tmp(
        "v06_map_bad.prism",
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) nope)",
    );
    let (code, out) = prism(&["map", bad.to_str().unwrap(), "--format", "json"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"code\":\"E_UNBOUND\""));
    let missing_dir = tmp_path("v06_no_such_dir").join("map.html");
    let _ = fs::remove_dir_all(missing_dir.parent().unwrap());
    let (code, out) = prism(&[
        "map",
        "examples/accuracy.prism",
        "--out",
        missing_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(2));
    assert!(out.contains("\"code\":\"E_IO_WRITE\""));
}
