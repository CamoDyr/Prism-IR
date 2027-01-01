//! Regression tests for Block 3+4 contract, manifest, explain, and CLI safety fixes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use prism::explain::{render_json, render_markdown};
use prism::v10::check::{check_source, explain_source_with_target};
use prism::v10::profile::Profile;

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("prism-block3-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn prism(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), text)
}

fn has_code(src: &str, code: &str) -> bool {
    check_source(Profile::V10, src, None)
        .diagnostics
        .iter()
        .any(|d| d.code == code)
}

fn write_library(dir: &Path) -> PathBuf {
    let lib_dir = dir.join("lib");
    fs::create_dir_all(&lib_dir).unwrap();
    fs::write(
        lib_dir.join("lib1.prism"),
        r#"(lib lib1 (export inc))
(fn inc ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (+ x 1))
"#,
    )
    .unwrap();
    lib_dir
}

fn extract_hash(json: &str, field: &str) -> String {
    let marker = format!("\"{}\": \"", field);
    let start = json.find(&marker).unwrap() + marker.len();
    json[start..start + 64].to_string()
}

#[test]
fn contracts_reject_ret_and_higher_order_calls() {
    let ret = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post (ret true))
      (example (x 1) => 1) (example (x 2) => 2) x)"#;
    assert!(has_code(ret, "E_CONTRACT_TYPE"));
    let map = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post (map f x))
      (example (x 1) => 1) (example (x 2) => 2) x)"#;
    assert!(has_code(map, "E_CALL_IN_CONTRACT"));
}

#[test]
fn examples_are_required_ordered_and_literal() {
    let missing = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) x)"#;
    assert!(!check_source(Profile::V10, missing, None)
        .diagnostics
        .is_empty());
    let wrong_order = r#"(fn f ((x u32) (y u32)) -> u32 (cap none) (pre true) (post true)
      (example (y 2) (x 1) => 3) (example (x 2) (y 3) => 5) (+ x y))"#;
    assert!(!check_source(Profile::V10, wrong_order, None)
        .diagnostics
        .is_empty());
    let nonliteral = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x (+ 1 1)) => 2) (example (x 3) => 3) x)"#;
    assert!(!check_source(Profile::V10, nonliteral, None)
        .diagnostics
        .is_empty());
}

#[test]
fn examples_minimum_duplicate_conflict_and_arity_rules() {
    let one = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) x)"#;
    assert!(check_source(Profile::V10, one, None).diagnostics.is_empty());
    let zero = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) x)"#;
    assert!(has_code(zero, "E_EXAMPLE_MISSING"));
    let duplicate = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 01) => 1) x)"#;
    assert!(has_code(duplicate, "E_EXAMPLE"));
    let conflict = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 1) => 2) x)"#;
    assert!(has_code(conflict, "E_EXAMPLE"));
    let unknown = r#"(fn f ((x u32) (y u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) (z 2) => 3) (example (x 2) (y 3) => 5) (+ x y))"#;
    assert!(has_code(unknown, "E_EXAMPLE"));
    let extra = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) (x 2) => 1) (example (x 2) => 2) x)"#;
    assert!(has_code(extra, "E_EXAMPLE"));
    let missing_arg = r#"(fn f ((x u32) (y u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 3) (example (x 2) (y 3) => 5) (+ x y))"#;
    assert!(has_code(missing_arg, "E_EXAMPLE"));
}

#[test]
fn v10_runtime_names_are_mangled_for_functions_params_and_lets() {
    let src = r#"
(fn prism_charge ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn prism_panic ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn fuel ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn PRISM_X ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn _prism_x ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn PrismError ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn g ((fuel u32) (prism_charge u32)) -> u32 (cap none) (pre true) (post true)
  (example (fuel 1) (prism_charge 2) => 3)
  (example (fuel 2) (prism_charge 3) => 5)
  (let ((prism_panic u32 (+ fuel prism_charge))) prism_panic))
"#;
    let checked = check_source(Profile::V10, src, None);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let code = prism::v10::cg::rust::generate(Profile::V10, &checked.module);
    assert_eq!(code.matches("pub fn prism_charge(").count(), 1, "{}", code);
    assert_eq!(code.matches("pub fn prism_panic(").count(), 1, "{}", code);
    assert!(!code.contains("pub fn fuel("), "{}", code);
    assert!(!code.contains("pub fn PRISM_X("), "{}", code);
    assert!(!code.contains("pub fn _prism_x("), "{}", code);
    assert!(!code.contains("pub fn PrismError("), "{}", code);
    assert!(code.contains("p_fuel"), "{}", code);
    assert!(code.contains("p_prism__charge"), "{}", code);
    let py = prism::v10::cg::py::generate(&checked.module);
    assert!(!py.contains("def prism_charge("), "{}", py);
    assert!(!py.contains("def fuel("), "{}", py);
}

#[test]
fn v10_runtime_name_import_alias_is_reserved() {
    let dir = temp_dir("runtime-alias");
    let lib_dir = write_library(&dir);
    let src = r#"(use "lib1" (inc as prism_charge))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3) (call prism_charge x))"#;
    let checked = check_source(Profile::V10, src, Some(&lib_dir));
    assert!(
        checked
            .diagnostics
            .iter()
            .any(|d| d.code == "E_RESERVED_IDENT"),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn catalog_rejects_invalid_caps_types_contracts_examples_exports_and_names() {
    let valid = "(lib lib1 (export inc))\n(fn inc ((x u32)) -> u32\n  (cap none) (pre true) (post true)\n  (example (x 1) => 2) (example (x 2) => 3)\n  (+ x 1))\n";
    let cases = [
        ("cap", valid.replace("(cap none)", "(cap teleport)")),
        ("type", valid.replace("(+ x 1)", "true")),
        ("contract", valid.replace("(pre true) ", "")),
        (
            "example",
            valid.replace("  (example (x 1) => 2) (example (x 2) => 3)\n", ""),
        ),
        ("export", valid.replace("(export inc)", "(export missing)")),
        ("name", valid.replace("(lib lib1", "(lib other")),
        (
            "duplicate-export",
            valid.replace("(export inc)", "(export inc inc)"),
        ),
    ];
    for (name, src) in cases {
        let dir = temp_dir(&format!("catalog-{}", name));
        let lib = dir.join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("lib1.prism"), src).unwrap();
        assert!(
            prism::catalog::catalog(&lib, false).is_err(),
            "catalog case {}",
            name
        );
    }
    let dir = temp_dir("catalog-uppercase");
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(lib.join("lib1.PRISM"), valid).unwrap();
    let err = prism::catalog::catalog(&lib, false).unwrap_err();
    assert!(err.iter().any(|d| d.code == "E_IMPORT"), "{:?}", err);
    let dir = temp_dir("catalog-nonregular");
    let lib = dir.join("lib");
    fs::create_dir_all(lib.join("bad.prism")).unwrap();
    fs::write(lib.join("lib1.prism"), valid).unwrap();
    let err = prism::catalog::catalog(&lib, false).unwrap_err();
    assert!(err.iter().any(|d| d.code == "E_IMPORT"), "{:?}", err);
    let dir = temp_dir("catalog-invalid-name");
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(
        lib.join("Bad-Name.prism"),
        valid.replace("lib1", "Bad-Name"),
    )
    .unwrap();
    assert!(prism::catalog::catalog(&lib, false).is_err());
}

#[test]
fn output_aliasing_rejects_case_variants_library_and_manifest_hardlink() {
    let dir = temp_dir("output-alias");
    let a = dir.join("Out.rs");
    let b = dir.join("out.rs");
    let err =
        prism::backup::write_outputs_code(&[(&a, b"a"), (&b, b"b")], false, "E_IO").unwrap_err();
    assert_eq!(err.code, "E_PROTECTED_PATH");
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(lib.join("UP.PRISM"), "sentinel").unwrap();
    let main = dir.join("main.prism");
    let reserved = prism::backup::reserved_inputs(&main, Some(&lib)).unwrap();
    assert!(reserved.iter().any(|p| p.ends_with("UP.PRISM")));
    assert!(prism::backup::reserved_inputs(&main, Some(&dir.join("missing-lib"))).is_err());
    let lib_dir = write_library(&dir);
    let src = "(use \"lib1\" (inc as inc2))\n(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)\n  (example (x 1) => 2) (example (x 2) => 3) (call inc2 x))\n";
    fs::write(&main, src).unwrap();
    let library_before = fs::read_to_string(lib_dir.join("lib1.prism")).unwrap();
    let library_out = lib_dir.join("LIB1.PRISM");
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "--lib-dir",
        lib_dir.to_str().unwrap(),
        "-o",
        library_out.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", stdout);
    assert_eq!(
        fs::read_to_string(lib_dir.join("lib1.prism")).unwrap(),
        library_before
    );
    let plain = dir.join("plain.prism");
    fs::write(&plain, "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)\n").unwrap();
    let out = dir.join("out.rs");
    fs::write(&out, "sentinel").unwrap();
    fs::hard_link(&out, dir.join("out.rs.manifest.json")).unwrap();
    let (code, stdout) = prism(&[
        "build",
        plain.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        out.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", stdout);
    assert_eq!(fs::read_to_string(&out).unwrap(), "sentinel");
}

#[test]
fn import_alias_cannot_shadow_local_function() {
    let dir = temp_dir("alias");
    let lib_dir = write_library(&dir);
    let src = r#"(use "lib1" (inc as f))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)"#;
    let checked = check_source(Profile::V10, src, Some(&lib_dir));
    assert!(checked.diagnostics.iter().any(|d| d.code == "E_IMPORT"));
}

#[test]
fn v09_reserved_runtime_identifier_is_rejected() {
    let src = r#"(fn f ((fuel u32)) -> u32 (cap none) (pre true) (post true)
      (example (fuel 1) => 1) fuel)"#;
    assert!(prism::compile_source(src).is_err());
}

#[test]
fn python_early_ret_uses_private_exception() {
    let src = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 0) => 0)
      (if (> x 0) (ret x) 0))"#;
    let checked = check_source(Profile::V10, src, None);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let code = prism::v10::cg::py::generate(&checked.module);
    assert!(code.contains("_PrismReturn"));
    assert!(code.contains("except _PrismReturn"));
}

#[test]
fn manifest_and_explain_use_real_library_artifacts() {
    let dir = temp_dir("manifest");
    let lib_dir = write_library(&dir);
    let main = dir.join("main.prism");
    let src = r#"(use "lib1" (inc as inc2))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3) (call inc2 x))
"#;
    fs::write(&main, src).unwrap();
    let report = explain_source_with_target(Profile::V10, src, Some(&lib_dir), "python");
    assert!(report.ok, "{:?}", report.diagnostics);
    assert_eq!(report.modules, 2);
    assert_eq!(report.functions, 2);
    assert_eq!(report.tests, 4);
    assert!(report
        .capabilities
        .iter()
        .any(|c| c.module == "lib1" && c.function == "lib1__inc"));
    let json = render_json(&report);
    assert!(json.contains("\"profile\": \"v10\""));
    assert!(json.contains("\"target\": \"python\""));
    assert!(json.contains("\"fuel_default\":100010"));
    assert!(json.contains("\"fs_max_total_write_bytes\":5242880"));
    assert!(json.contains("\"rust_sha256\": null"));
    let markdown = render_markdown(&report);
    assert!(markdown.contains("Trace of all 28 safety rules"));
    assert!(markdown.contains("Generated Python SHA-256"));

    let out = dir.join("out.py");
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "--target",
        "python",
        "--lib-dir",
        lib_dir.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{}", stdout);
    let manifest_path = dir.join("out.py.manifest.json");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("\"profile\":\"v10\""));
    assert!(manifest.contains("\"target\":\"python\""));
    assert!(manifest.contains("\"modules\":2"));
    assert!(manifest.contains("\"name\":\"lib1\""));
    assert!(manifest.contains("\"name\":\"lib1__inc\",\"module\":\"lib1\""));
    assert!(manifest.contains("\"test_count\":4"));
    assert!(!manifest.contains("\"rust_sha256\""));
    let code_hash = prism::sha256::sha256_hex(&fs::read(&out).unwrap());
    assert!(manifest.contains(&format!("\"code_sha256\":\"{}\"", code_hash)));

    let (code, explain) = prism(&[
        "explain",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "--target",
        "python",
        "--lib-dir",
        lib_dir.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(code, Some(0), "{}", explain);
    assert_eq!(extract_hash(&explain, "code_sha256"), code_hash);
    assert_eq!(
        extract_hash(&explain, "manifest_sha256"),
        prism::sha256::sha256_hex(&fs::read(&manifest_path).unwrap())
    );
}

#[test]
fn invalid_capability_explain_has_error_row_and_no_artifact_hashes() {
    let src = r#"(fn f ((x u32)) -> u32 (cap teleport) (pre true) (post true)
      (example (x 1) => 1) (example (x 2) => 2) x)"#;
    let report = explain_source_with_target(Profile::V10, src, None, "rust");
    assert!(!report.ok);
    assert_eq!(report.capabilities[0].status, "error");
    assert!(report.code_sha256.is_empty());
    assert!(report.manifest_sha256.is_empty());
    assert!(render_json(&report).contains("\"code_sha256\": null"));
}

#[test]
fn force_cannot_overwrite_protected_file_or_source() {
    let dir = temp_dir("force");
    let main = dir.join("main.prism");
    let src = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 2) => 2) x)
"#;
    fs::write(&main, src).unwrap();
    let protected = dir.join("Cargo.lock");
    fs::write(&protected, "sentinel").unwrap();
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        protected.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", stdout);
    assert_eq!(fs::read_to_string(&protected).unwrap(), "sentinel");
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        main.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", stdout);
    assert_eq!(fs::read_to_string(&main).unwrap(), src);
}
