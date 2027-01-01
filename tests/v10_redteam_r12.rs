//! Consolidated Round 12 regression tests (audit findings closed in blocks 1-3).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use prism::v10::check::check_source;
use prism::v10::profile::Profile;

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("prism-r12-{}-{}", std::process::id(), name));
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

fn has_code(src: &str, profile: Profile, code: &str) -> bool {
    check_source(profile, src, None)
        .diagnostics
        .iter()
        .any(|d| d.code == code)
}

#[test]
fn parser_nested_arr_and_trailing_bytes_are_bounded_errors() {
    let dir = temp_dir("parser");
    let prim = dir.join("nested.prism");
    let ty = format!("{}u8{}", "(arr ".repeat(5000), " 1)".repeat(5000));
    fs::write(
        &prim,
        format!(
            "(fn f ((x {})) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) 1)",
            ty
        ),
    )
    .unwrap();
    let (code, out) = prism(&["check", prim.to_str().unwrap(), "--profile", "v10"]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(
        out.contains("E_ARRAY_NESTED") || out.contains("E_DEPTH"),
        "{}",
        out
    );
    assert!(!out.contains("overflowed"), "{}", out);
    let trailing = dir.join("trailing.prism");
    fs::write(
        &trailing,
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1) b\"unterminated",
    )
    .unwrap();
    let (code, out) = prism(&["check", trailing.to_str().unwrap(), "--profile", "v10"]);
    assert_eq!(code, Some(1), "{}", out);
    assert!(out.contains("E_LEX"), "{}", out);
}

#[test]
fn contracts_reject_ret_and_callback_calls() {
    let ret = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post (ret true))
      (example (x 1) => 1) (example (x 2) => 2) x)"#;
    assert!(has_code(ret, Profile::V10, "E_CONTRACT_TYPE"));
    for call in ["map", "filter", "fold"] {
        let body = match call {
            "map" => "(map f x)",
            "filter" => "(filter f x)",
            _ => "(fold f 0 x)",
        };
        let src = format!(
            "(fn f ((x u32)) -> u32 (cap none) (pre {}) (post true) (example (x 1) => 1) (example (x 2) => 2) x)",
            body
        );
        assert!(
            has_code(&src, Profile::V10, "E_CALL_IN_CONTRACT"),
            "callback {} in contract not rejected",
            call
        );
    }
}

#[test]
fn examples_duplicates_conflicts_and_missing_are_rejected() {
    let zero = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) x)"#;
    assert!(has_code(zero, Profile::V10, "E_EXAMPLE_MISSING"));
    let duplicate = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 01) => 1) x)"#;
    assert!(has_code(duplicate, Profile::V10, "E_EXAMPLE"));
    let conflict = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 1) => 2) x)"#;
    assert!(has_code(conflict, Profile::V10, "E_EXAMPLE"));
    let wrong_order = r#"(fn f ((x u32) (y u32)) -> u32 (cap none) (pre true) (post true)
      (example (y 2) (x 1) => 3) (example (x 2) (y 3) => 5) (+ x y))"#;
    assert!(has_code(wrong_order, Profile::V10, "E_EXAMPLE"));
}

#[test]
fn force_cannot_overwrite_protected_file_or_alias_source() {
    let dir = temp_dir("force");
    let main = dir.join("main.prism");
    let src = r#"(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
      (example (x 1) => 1) (example (x 2) => 2) x)
"#;
    fs::write(&main, src).unwrap();
    let protected = dir.join("Cargo.lock");
    fs::write(&protected, "sentinel").unwrap();
    let (code, out) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        protected.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", out);
    assert_eq!(fs::read_to_string(&protected).unwrap(), "sentinel");
    let (code, out) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        main.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", out);
    assert_eq!(fs::read_to_string(&main).unwrap(), src);
}

#[test]
fn catalog_rejects_invalid_library_entries_and_uppercase_extension() {
    let valid = "(lib lib1 (export inc))\n(fn inc ((x u32)) -> u32\n  (cap none) (pre true) (post true)\n  (example (x 1) => 2) (example (x 2) => 3)\n  (+ x 1))\n";
    for (name, src) in [
        ("cap", valid.replace("(cap none)", "(cap teleport)")),
        ("type", valid.replace("(+ x 1)", "true")),
        ("export", valid.replace("(export inc)", "(export missing)")),
    ] {
        let dir = temp_dir(&format!("catalog-{}", name));
        let lib = dir.join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("lib1.prism"), src).unwrap();
        assert!(prism::catalog::catalog(&lib, false).is_err(), "{}", name);
    }
    let dir = temp_dir("catalog-upper");
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(lib.join("lib1.PRISM"), valid).unwrap();
    let err = prism::catalog::catalog(&lib, false).unwrap_err();
    assert!(err.iter().any(|d| d.code == "E_IMPORT"), "{:?}", err);
    let dir = temp_dir("catalog-dir");
    let lib = dir.join("lib");
    fs::create_dir_all(lib.join("bad.prism")).unwrap();
    fs::write(lib.join("lib1.prism"), valid).unwrap();
    assert!(prism::catalog::catalog(&lib, false).is_err());
}

#[test]
fn output_path_cannot_alias_library_or_manifest() {
    let dir = temp_dir("alias");
    let main = dir.join("main.prism");
    let src = r#"(use "lib1" (inc))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3) (call inc x))
"#;
    fs::write(&main, src).unwrap();
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    let lib_src = "(lib lib1 (export inc))\n(fn inc ((x u32)) -> u32\n  (cap none) (pre true) (post true)\n  (example (x 1) => 2) (example (x 2) => 3)\n  (+ x 1))\n";
    let lib_file = lib.join("lib1.prism");
    fs::write(&lib_file, lib_src).unwrap();
    let (code, out) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "--lib-dir",
        lib.to_str().unwrap(),
        "-o",
        lib_file.to_str().unwrap(),
        "--force",
    ]);
    assert_ne!(code, Some(0), "{}", out);
    assert_eq!(fs::read_to_string(&lib_file).unwrap(), lib_src);
}
