//! Integration tests for error families, diagnostics, and edge-case rejection.

mod common;

use prism::diagnostics::{self, Diagnostic};

use common::{error_codes, fn_with, has_code};

#[test]
fn error_families_have_stable_codes() {
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) \"bad\\q\")",
        "E_LEX",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) 12abc)",
        "E_LEX",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) foo-bar)",
        "E_IDENT",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x",
        "E_PAREN",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x))",
        "E_PAREN",
    );
    has_code("", "E_NO_FUNCTIONS");
    has_code(
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)",
        "E_DUPLICATE_FN",
    );
    has_code(
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) x (pre true))",
        "E_SYNTAX",
    );
    has_code("(unknown 1)", "E_SYNTAX");
    has_code(&fn_with("(while x)"), "E_UNKNOWN_FORM");
    has_code(&fn_with("(f 1)"), "E_UNKNOWN_FORM");
    has_code(
        "(fn result () -> u32 (cap none) (pre true) (post true) (example => 1) 1)",
        "E_RESERVED_IDENT",
    );
    has_code(
        "(fn f ((x u32) (x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)",
        "E_DUPLICATE_BINDING",
    );
    has_code(
        &fn_with("(let ((y u32 1) (y u32 2)) y)"),
        "E_DUPLICATE_BINDING",
    );
    has_code(&fn_with("(let ((result u32 1)) 1)"), "E_RESERVED_IDENT");
    has_code(&fn_with("(+ x y)"), "E_UNBOUND");
    has_code(&fn_with("(+ x true)"), "E_TYPE");
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (if x 1 2))",
        "E_TYPE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre x) (post true) (example (x 1) => 1) x)",
        "E_CONTRACT_TYPE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post x) (example (x 1) => 1) x)",
        "E_CONTRACT_TYPE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (pre true) (post true) (example (x 1) => 1) x)",
        "E_CAP_MISSING",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (cap none) (pre true) (post true) (example (x 1) => 1) x)",
        "E_CAP_DUPLICATE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap process) (pre true) (post true) (example (x 1) => 1) x)",
        "E_CAP_UNKNOWN",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap warp) (pre true) (post true) (example (x 1) => 1) x)",
        "E_CAP_UNKNOWN",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (post true) (example (x 1) => 1) x)",
        "E_PRE_MISSING",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (example (x 1) => 1) x)",
        "E_POST_MISSING",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) x)",
        "E_EXAMPLE_MISSING",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (y 1) => 1) x)",
        "E_EXAMPLE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => true) x)",
        "E_EXAMPLE",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (ret true))",
        "E_TYPE",
    );
}

#[test]
fn diagnostics_are_sorted_canonical_and_escaped() {
    let src = "(fn bad ((s str)) -> u32\n  (cap teleport)\n  (pre (!= s \"q\\\"\"))\n  (post true)\n  (example (s \"a\") => 1)\n  (+ y 1)\n)";
    let errs = error_codes(src);
    let keys: Vec<(usize, usize, String)> = errs
        .iter()
        .map(|e| (e.line, e.col, e.code.clone()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    let cap = errs.iter().find(|e| e.code == "E_CAP_UNKNOWN").unwrap();
    assert_eq!(cap.node, "cap teleport");
    assert_eq!((cap.line, cap.col), (2, 3));
    assert_eq!(
        diagnostics::error_json(std::slice::from_ref(cap)),
        "{\"status\":\"error\",\"errors\":[{\"code\":\"E_CAP_UNKNOWN\",\"node\":\"cap teleport\",\"line\":2,\"col\":3,\"message\":\"Unknown capability 'teleport'\",\"hint\":\"Use one of: none, fs_read, fs_write.\"}]}"
    );
    let d = Diagnostic::new("E_IO", "a\"b\\c\nd\u{1}", 1, 1, "m\"", "h\t");
    let json = diagnostics::error_json(&[d]);
    assert!(json.contains("\"node\":\"a\\\"b\\\\c\\nd\\u0001\""));
    assert!(json.contains("\"message\":\"m\\\"\""));
    assert!(json.contains("\"hint\":\"h\\t\""));
}

#[test]
fn rejects_unicode_whitespace_atoms_and_lone_underscore() {
    for ch in ['\u{00A0}', '\u{000B}', '\u{3000}'] {
        let src = format!(
            "(fn f () -> u32 (cap none){} (pre true) (post true) (example => 1) 1)",
            ch
        );
        has_code(&src, "E_IDENT");
    }
    has_code(
        "(fn _ () -> u32 (cap none) (pre true) (post true) (example => 1) 1)",
        "E_RESERVED_IDENT",
    );
    has_code(
        "(fn f ((_ u32)) -> u32 (cap none) (pre true) (post true) (example (_ 1) => 1) 1)",
        "E_RESERVED_IDENT",
    );
    has_code(&fn_with("(let ((_ u32 1)) x)"), "E_RESERVED_IDENT");
}

#[test]
fn rejects_ret_inside_contracts() {
    has_code(
        "(fn f () -> bool (cap none) (pre (if true (ret true) false)) (post true) (example => true) true)",
        "E_CONTRACT_TYPE",
    );
    has_code(
        "(fn f () -> bool (cap none) (pre true) (post (if true (ret false) true)) (example => true) true)",
        "E_CONTRACT_TYPE",
    );
    has_code(
        "(fn f () -> bool (cap none) (pre (let ((x bool (ret true))) x)) (post true) (example => true) true)",
        "E_CONTRACT_TYPE",
    );
}

#[test]
fn bool_expectation_yields_literal_errors() {
    has_code(
        "(fn f () -> i64 (cap none) (pre true) (post true) (example => 2) (if 1 2 3))",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) (and 1 true))",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) (or true 1))",
        "E_LITERAL",
    );
    has_code(
        "(fn f () -> bool (cap none) (pre true) (post true) (example => true) (not 1))",
        "E_LITERAL",
    );
}
