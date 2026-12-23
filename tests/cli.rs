//! Integration tests for the Prism-IR CLI, GBNF export, and fixtures.

mod common;

use std::fs;

use common::{error_codes, prism, root, tmp_path, write_tmp};

#[test]
fn cli_check_and_build_json_contracts() {
    let (code, out) = prism(&["check", "examples\\accuracy.prism"]);
    assert_eq!(code, Some(0));
    assert_eq!(out.trim(), "{\"status\":\"ok\",\"functions\":1}");

    let (code, out) = prism(&["check", "fixtures\\invalid\\cap_denied.prism"]);
    assert_eq!(code, Some(1));
    assert!(out.trim().starts_with("{\"status\":\"error\",\"errors\":["));
    assert!(out.contains("\"code\":\"E_CAP_DENIED\""));
    assert!(out.contains("\"node\":\"read-file \\\"data.txt\\\"\""));
    assert_eq!(out.lines().count(), 1);

    let out_rel = "target/test-tmp/it_cli_build.rs";
    let _ = fs::remove_file(root().join(out_rel));
    let _ = fs::remove_file(root().join(format!("{}.manifest.json", out_rel)));
    let (code, out) = prism(&["build", "examples\\accuracy.prism", "-o", out_rel]);
    assert_eq!(code, Some(0), "{}", out);
    let expected = format!(
        "{{\"status\":\"ok\",\"output\":\"{}\",\"manifest\":\"{}.manifest.json\",\"functions\":1}}",
        out_rel, out_rel
    );
    assert_eq!(out.trim(), expected);
    assert!(root().join(out_rel).exists());
    assert!(root().join(format!("{}.manifest.json", out_rel)).exists());
}

#[test]
fn cli_build_failure_leaves_output_and_manifest_untouched() {
    let src = write_tmp(
        "it_bad_cap.prism",
        "(fn bad () -> bool\n  (cap fs_read)\n  (pre true)\n  (post true)\n  (example => true)\n  (write-file \"out.txt\" \"x\"))\n",
    );
    let out_rs = write_tmp("it_sentinel.rs", "SENTINEL_RUST");
    let out_man = write_tmp("it_sentinel.rs.manifest.json", "SENTINEL_MANIFEST");
    let (code, out) = prism(&[
        "build",
        src.to_str().unwrap(),
        "-o",
        out_rs.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(out.contains("\"code\":\"E_CAP_DENIED\""));
    assert_eq!(fs::read_to_string(&out_rs).unwrap(), "SENTINEL_RUST");
    assert_eq!(fs::read_to_string(&out_man).unwrap(), "SENTINEL_MANIFEST");
    let absent = tmp_path("it_absent.rs");
    let _ = fs::remove_file(&absent);
    let (code, _) = prism(&[
        "build",
        src.to_str().unwrap(),
        "-o",
        absent.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(1));
    assert!(!absent.exists());
}

#[test]
fn cli_usage_errors_exit_two_with_json() {
    for args in [
        vec![],
        vec!["frobnicate"],
        vec!["check"],
        vec!["check", "a.prism", "b.prism"],
        vec!["build", "examples\\accuracy.prism"],
        vec!["build", "examples\\accuracy.prism", "-o"],
        vec!["emit-gbnf", "extra"],
    ] {
        let (code, out) = prism(&args);
        assert_eq!(code, Some(2), "args={:?} out={}", args, out);
        assert!(out.trim().starts_with("{\"status\":\"error\""), "{}", out);
        assert!(out.contains("\"code\":\"E_USAGE\""), "{}", out);
    }
}

#[test]
fn cli_io_errors_distinguish_read_and_write_exit_codes() {
    let (code, out) = prism(&["check", "target/test-tmp/no_such_file.prism"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"code\":\"E_IO\""));
    let missing_dir_out = "target/test-tmp/no_such_dir/out.rs";
    let (code, out) = prism(&["build", "examples\\accuracy.prism", "-o", missing_dir_out]);
    assert_eq!(code, Some(2), "{}", out);
    assert!(out.contains("\"code\":\"E_IO\""));
}

#[test]
fn cli_build_manifest_hashes_match_file_bytes() {
    let rel = "target/test-tmp/it_hash.rs";
    let _ = fs::remove_file(root().join(rel));
    let _ = fs::remove_file(root().join(format!("{}.manifest.json", rel)));
    let (code, out) = prism(&["build", "examples\\accuracy.prism", "-o", rel]);
    assert_eq!(code, Some(0), "{}", out);
    let src = fs::read(root().join("examples").join("accuracy.prism")).unwrap();
    let rust = fs::read(root().join(rel)).unwrap();
    let man = fs::read_to_string(root().join(format!("{}.manifest.json", rel))).unwrap();
    assert!(man.contains(&format!(
        "\"source_sha256\":\"{}\"",
        prism::sha256::sha256_hex(&src)
    )));
    assert!(man.contains(&format!(
        "\"rust_sha256\":\"{}\"",
        prism::sha256::sha256_hex(&rust)
    )));
    assert!(rust.starts_with(b"#![forbid(unsafe_code)]\n"));
    let text = String::from_utf8(rust).unwrap();
    for bad in [
        "unsafe {",
        "unsafe fn",
        "std::process",
        "std::net",
        "std::fs",
    ] {
        assert!(!text.contains(bad), "generated Rust contains {}", bad);
    }
}

#[test]
fn cli_emit_gbnf_has_all_required_tokens() {
    let (code, out) = prism(&["emit-gbnf"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("root ::="));
    assert!(out.len() >= 500);
    for tok in [
        "fn",
        "let",
        "if",
        "ret",
        "pre",
        "post",
        "example",
        "cap",
        "and",
        "or",
        "not",
        "to-f64",
        "u32",
        "i64",
        "f64",
        "bool",
        "str",
        "+",
        "-",
        "*",
        "/",
        "==",
        "!=",
        "<",
        "<=",
        ">",
        ">=",
        "->",
        "=>",
        "module",
        "function",
        "param",
        "type",
        "clause",
        "expression",
        "literal",
        "identifier",
        "number",
        "string",
    ] {
        assert!(out.contains(tok), "grammar missing {}", tok);
    }
}

#[test]
fn valid_fixtures_compile_and_invalid_fixtures_reject() {
    let valid_dir = root().join("fixtures").join("valid");
    for entry in fs::read_dir(&valid_dir).unwrap() {
        let p = entry.unwrap().path();
        let src = fs::read_to_string(&p).unwrap();
        assert!(
            prism::compile_source(&src).is_ok(),
            "valid fixture failed: {:?}",
            p
        );
    }
    let invalid_dir = root().join("fixtures").join("invalid");
    let mut count = 0;
    for entry in fs::read_dir(&invalid_dir).unwrap() {
        let p = entry.unwrap().path();
        let src = fs::read_to_string(&p).unwrap();
        let errs = error_codes(&src);
        assert!(!errs.is_empty(), "invalid fixture passed: {:?}", p);
        count += 1;
    }
    assert!(
        count >= 10,
        "expected >= 10 invalid fixtures, found {}",
        count
    );
}

#[test]
fn depth_exactly_128_is_not_a_depth_error() {
    let src = format!(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) {}true{})",
        "(not ".repeat(124),
        ")".repeat(124)
    );
    match prism::compile_source(&src) {
        Ok(_) => {}
        Err(e) => assert!(
            !e.iter().any(|d| d.code == "E_DEPTH"),
            "depth <= 128 must not be E_DEPTH: {:?}",
            e
        ),
    }
}

#[test]
fn cli_legal_depth_73_succeeds_with_json() {
    let src = format!(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) {}true{})",
        "(not ".repeat(72),
        ")".repeat(72)
    );
    let p = write_tmp("it_depth73.prism", &src);
    let (code, out) = prism(&["check", p.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{}", out);
    assert!(out.contains("\"status\":\"ok\""));
}
