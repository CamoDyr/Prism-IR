//! Integration tests for Prism-IR compilation and generated Rust.

mod common;

use std::fs;
use std::process::Command;

use common::{error_codes, has_code, root, tmp_path, write_tmp};

#[test]
fn compiles_accuracy_and_generated_rust_tests_pass() {
    let src = fs::read_to_string(root().join("examples").join("accuracy.prism")).unwrap();
    let c = prism::compile_source(&src).expect("accuracy compiles");
    assert_eq!(c.functions, 1);
    assert_eq!(c.test_count, 2);
    assert!(c.rust.starts_with("#![forbid(unsafe_code)]\n"));
    assert!(c.rust.contains("Precondition failed: (> total 0)"));
    assert!(c
        .rust
        .contains("Postcondition failed: (and (>= result 0.0) (<= result 100.0))"));
    assert!(c.rust.contains("fn test_accuracy_examples()"));
    let rs = write_tmp("it_accuracy.rs", &c.rust);
    let exe = tmp_path("it_accuracy_tests.exe");
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe).output().expect("run tests");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
}

#[test]
fn supports_every_expression_form() {
    let src = r#"
(fn all_forms ((a i64) (b i64) (s str)) -> i64
  (cap none)
  (pre (and (not false) (or (== s "x") (!= s "y"))))
  (post (and (>= result -100) (<= result 100)))
  (example (a 4) (b 2) (s "x") => 2)
  (let ((q i64 (/ a b))
        (flag bool (< q 3)))
    (if flag q -100)))
(fn to_float ((x u32)) -> f64
  (cap none)
  (pre (> x 0))
  (post (>= result 0.0))
  (example (x 4) => 4.0)
  (to-f64 x))
"#;
    let c = prism::compile_source(src).expect("all forms compile");
    assert_eq!(c.functions, 2);
    assert_eq!(c.test_count, 2);
    assert!(c.rust.contains("let q: i64"));
    assert!(c.rust.contains("if flag"));
    assert!(c.rust.contains("x as f64"));
    assert!(c.rust.contains("let q: i64 = a.checked_div(b).expect("));
    assert!(c.rust.contains("&&") && c.rust.contains("||") && c.rust.contains("!false"));
}

#[test]
fn supports_ret_in_if_and_top_level_ret() {
    let src =
        fs::read_to_string(root().join("fixtures").join("valid").join("if_ret.prism")).unwrap();
    let c = prism::compile_source(&src).expect("if_ret compiles");
    assert!(c.rust.contains("return a;"));
    assert!(c.rust.contains("return b;"));
    assert!(c.rust.contains("(|| -> i64"));
    assert!(c.rust.contains("test_max_i64_examples"));
}

#[test]
fn manifest_fields_match_spec_and_hashes() {
    let src = fs::read_to_string(root().join("examples").join("accuracy.prism")).unwrap();
    let c = prism::compile_source(&src).unwrap();
    let m = &c.manifest;
    assert!(m.contains("\"schema_version\":\"1.1\""));
    assert!(m.contains("\"compiler_version\":\"1.0.0\""));
    assert!(m.contains("\"params\":[\"hits:u32\",\"total:u32\"]"));
    assert!(m.contains("\"return_type\":\"f64\""));
    assert!(m.contains("\"capability\":\"none\""));
    assert!(m.contains("\"pre_count\":1"));
    assert!(m.contains("\"post_count\":1"));
    assert!(m.contains("\"example_count\":2"));
    assert!(m.contains("\"test_count\":2"));
    let src_hash = prism::sha256::sha256_hex(src.as_bytes());
    let rust_hash = prism::sha256::sha256_hex(c.rust.as_bytes());
    assert!(m.contains(&format!("\"source_sha256\":\"{}\"", src_hash)));
    assert!(m.contains(&format!("\"rust_sha256\":\"{}\"", rust_hash)));
    assert_eq!(src_hash.len(), 64);
}

#[test]
fn example_rendering_handles_strings_bools_and_float_integers() {
    let src = r#"
(fn check ((s str) (n i64)) -> bool
  (cap none)
  (pre true)
  (post true)
  (example (s "a\"b") (n -3) => true)
  (== s "a\"b"))
(fn half ((x u32)) -> f64
  (cap none)
  (pre true)
  (post (>= result 0.0))
  (example (x 3) => 1.5)
  (/ (to-f64 x) 2.0))
(fn whole ((x u32)) -> f64
  (cap none)
  (pre true)
  (post (>= result 0.0))
  (example (x 2) => 4)
  (to-f64 x))
"#;
    let c = prism::compile_source(src).unwrap();
    assert!(c.rust.contains(
        "check(std::borrow::Cow::Borrowed(\"a\\\"b\"), -3i64, &mut __prism_test_fuel), true, \"example 1\""
    ));
    assert!(c.rust.contains(
        "assert!((half(3u32, &mut __prism_test_fuel) - 1.5).abs() < 1e-9, \"example 1\")"
    ));
    assert!(c.rust.contains(
        "assert!((whole(2u32, &mut __prism_test_fuel) - 4.0).abs() < 1e-9, \"example 1\")"
    ));
    assert!(!c.rust.contains("unsafe {"));
}

#[test]
fn literal_ranges_and_adoption_work() {
    let ok =
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 4294967295) 4294967295)";
    let c = prism::compile_source(ok).unwrap();
    assert!(c.rust.contains("4294967295u32"));
    let ok_neg = "(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x -9223372036854775808) => -9223372036854775808) x)";
    let c = prism::compile_source(ok_neg).unwrap();
    assert!(c.rust.contains("-9223372036854775808i64"));
    let ok_f64 = "(fn f () -> f64 (cap none) (pre true) (post true) (example => 1) 1)";
    let c = prism::compile_source(ok_f64).unwrap();
    assert!(c.rust.contains("1.0"));
    has_code(
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 4294967296)",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> i64 (cap none) (pre true) (post true) (example => 1) 9223372036854775808)",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1.5)",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (let ((b bool 1)) x))",
        "E_LITERAL",
    );
}

#[test]
fn large_integer_literals_get_rust_suffixes() {
    let src = "(fn f () -> f64 (cap none) (pre true) (post true) (example => 4294967295.0) (to-f64 4294967295))";
    let c = prism::compile_source(src).unwrap();
    assert!(c.rust.contains("4294967295i64 as f64"));
    let src =
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) (> 5000000000 0))";
    let c = prism::compile_source(src).unwrap();
    assert!(c.rust.contains("5000000000i64 > 0i64"));
}

#[test]
fn literal_adopts_other_operand_type_not_outer_expectation() {
    let src =
        "(fn f ((x u32)) -> f64 (cap none) (pre true) (post true) (example (x 1) => 2.0) (+ x 1))";
    let errs = error_codes(src);
    assert!(errs.iter().any(|e| e.code == "E_TYPE"));
    let ok =
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))";
    let c = prism::compile_source(ok).unwrap();
    assert!(c.rust.contains("x.checked_add(1u32).expect("));
}

#[test]
fn integer_overflow_is_checked_not_wrapped() {
    let src = "(fn inc ((x i64)) -> i64 (cap none) (pre true) (post true) \
               (example (x 9223372036854775807) => 0) (+ x 1))";
    let c = prism::compile_source(src).expect("overflow fixture compiles");
    assert!(c.rust.contains("x.checked_add(1i64)"));
    assert!(c.rust.contains("Prism-IR add failure"));
    let rs = write_tmp("it_overflow.rs", &c.rust);
    let exe = tmp_path("it_overflow_tests.exe");
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe).output().expect("run tests");
    assert!(!run.status.success(), "overflow must not be accepted");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(combined.contains("Prism-IR add failure"), "{}", combined);
}

#[test]
fn generated_rust_with_control_flow_passes_deny_warnings() {
    let src = r#"
(fn classify ((score i64) (bonus i64)) -> i64
  (cap none)
  (pre (and (>= score 0) (<= score 100)))
  (post (and (>= result 0) (<= result 110)))
  (example (score 50) (bonus 5) => 55)
  (example (score 0) (bonus 0) => 0)
  (if (or (== score 0) (< bonus 0))
      (ret score)
      (let ((total i64 (+ score bonus)))
        (if (> total 100) (ret 100) total))))
"#;
    let c = prism::compile_source(src).expect("control-flow fixture compiles");
    let rs = write_tmp("it_deny_warnings.rs", &c.rust);
    let exe = tmp_path("it_deny_warnings_tests.exe");
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc -D warnings failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe).output().expect("run tests");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
}

#[test]
fn legal_nesting_depth_does_not_overflow_or_false_depth_error() {
    let src = format!(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) {}true{})",
        "(not ".repeat(72),
        ")".repeat(72)
    );
    let c = prism::compile_source(&src).expect("depth 73 must compile");
    assert!(c.rust.contains("!true"));
}
