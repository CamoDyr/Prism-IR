//! Integration tests for Prism-IR v0.3 static diagnostics and safety rules.

mod common;

use common::{error_codes, has_code};

fn callee() -> &'static str {
    "(fn g ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)\n"
}

#[test]
fn v03_call_resolution_and_type_errors() {
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call nope x))",
        "E_UNKNOWN_FN",
    );
    has_code(
        &format!(
            "{}(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call g x x))",
            callee()
        ),
        "E_CALL_ARITY",
    );
    has_code(
        &format!(
            "{}(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call g))",
            callee()
        ),
        "E_CALL_ARITY",
    );
    has_code(
        &format!(
            "{}(fn f ((x i64)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (call g x))",
            callee()
        ),
        "E_TYPE",
    );
    has_code(
        &format!(
            "{}(fn f ((x bool)) -> u32 (cap none) (pre true) (post true) (example (x true) => 1) (call g x))",
            callee()
        ),
        "E_TYPE",
    );
    has_code(
        &format!(
            "{}(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (call g 1.5))",
            callee()
        ),
        "E_TYPE",
    );
    let bool_callee =
        "(fn gb ((x bool)) -> u32 (cap none) (pre true) (post true) (example (x true) => 1) 1)\n";
    has_code(
        &format!(
            "{}(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (call gb 1))",
            bool_callee
        ),
        "E_TYPE",
    );
}

#[test]
fn v03_recursion_is_rejected() {
    has_code(
        "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call f n))",
        "E_RECURSION",
    );
    let mutual = r#"
(fn even ((n u32)) -> bool
  (cap none) (pre true) (post true) (example (n 0) => true)
  (call odd n))
(fn odd ((n u32)) -> bool
  (cap none) (pre true) (post true) (example (n 0) => false)
  (call even n))
"#;
    let errs = error_codes(mutual);
    assert!(
        errs.iter().any(|e| e.code == "E_RECURSION"),
        "{:?}",
        errs.iter().map(|e| &e.code).collect::<Vec<_>>()
    );
    let three = r#"
(fn a ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call b n))
(fn b ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call c n))
(fn c ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 1) (call a n))
"#;
    has_code(three, "E_RECURSION");
}

#[test]
fn v03_capability_propagation_follows_lattice() {
    let pure_b = "(fn pure_b ((x u32)) -> bool (cap none) (pre true) (post true) (example (x 1) => true) (> x 0))\n";
    let reader = "(fn reader ((p str)) -> bool (cap fs_read) (pre true) (post true) (example (p \"a.txt\") => true) (file-exists p))\n";
    let writer = "(fn writer ((p str)) -> bool (cap fs_write) (pre true) (post true) (example (p \"a.txt\") => true) (write-file p \"x\"))\n";
    let caller = |cap: &str, body: &str| {
        format!(
            "(fn f ((x u32) (p str)) -> bool (cap {}) (pre true) (post true) (example (x 1) (p \"a.txt\") => true) {})",
            cap, body
        )
    };
    has_code(
        &format!("{}{}{}", pure_b, reader, caller("none", "(call reader p)")),
        "E_CAP_DENIED",
    );
    has_code(
        &format!(
            "{}{}{}",
            pure_b,
            writer,
            caller("fs_read", "(call writer p)")
        ),
        "E_CAP_DENIED",
    );
    for (mods, cap, body) in [
        (
            format!("{}{}{}", pure_b, reader, writer),
            "none",
            "(call pure_b x)",
        ),
        (
            format!("{}{}{}", pure_b, reader, writer),
            "fs_read",
            "(call pure_b x)",
        ),
        (
            format!("{}{}{}", pure_b, reader, writer),
            "fs_write",
            "(call pure_b x)",
        ),
        (
            format!("{}{}{}", pure_b, reader, writer),
            "fs_read",
            "(call reader p)",
        ),
        (
            format!("{}{}{}", pure_b, reader, writer),
            "fs_write",
            "(call reader p)",
        ),
        (
            format!("{}{}{}", pure_b, reader, writer),
            "fs_write",
            "(call writer p)",
        ),
    ] {
        let src = format!("{}{}", mods, caller(cap, body));
        assert!(
            prism::compile_source(&src).is_ok(),
            "should compile: cap={} body={}",
            cap,
            body
        );
    }
}

#[test]
fn v03_contracts_forbid_calls_and_loops() {
    has_code(
        &format!(
            "{}(fn f ((x u32)) -> bool (cap none) (pre (== (call g x) 1)) (post true) (example (x 1) => true) (> x 0))",
            callee()
        ),
        "E_CALL_IN_CONTRACT",
    );
    has_code(
        &format!(
            "{}(fn f ((x u32)) -> bool (cap none) (pre true) (post (== (call g x) 1)) (example (x 1) => true) (> x 0))",
            callee()
        ),
        "E_CALL_IN_CONTRACT",
    );
    let loop_expr = "(loop_bounded ((i u32) 0 1) ((acc u32) 0) (max_steps 2) (+ acc i))";
    has_code(
        &format!(
            "(fn f ((x u32)) -> u32 (cap none) (pre (== {} 0)) (post true) (example (x 1) => 1) x)",
            loop_expr
        ),
        "E_LOOP_IN_CONTRACT",
    );
    has_code(
        &format!(
            "(fn f ((x u32)) -> u32 (cap none) (pre true) (post (== {} 0)) (example (x 1) => 1) x)",
            loop_expr
        ),
        "E_LOOP_IN_CONTRACT",
    );
}

#[test]
fn v03_loop_bound_literal_validation() {
    for bound in ["0", "100001", "-1", "1.5", "n"] {
        let src = format!(
            "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps {}) (+ acc i)))",
            bound
        );
        has_code(&src, "E_LOOP_BOUND");
    }
    for bound in ["1", "100000"] {
        let src = format!(
            "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps {}) (+ acc i)))",
            bound
        );
        assert!(prism::compile_source(&src).is_ok(), "bound {}", bound);
    }
}

#[test]
fn v03_loop_type_scope_and_binding_rules() {
    let loop_src = |decl: &str, start: &str, end: &str, init: &str, step: &str| {
        format!(
            "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i {}) {} {}) ((acc u32) {}) (max_steps 10) {}))",
            decl, start, end, init, step
        )
    };
    has_code(&loop_src("f64", "0.0", "n", "0.0", "acc"), "E_TYPE");
    has_code(&loop_src("bool", "true", "false", "0", "acc"), "E_TYPE");
    has_code(
        "(fn f ((n i64)) -> u32 (cap none) (pre true) (post true) (example (n 3) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) acc))",
        "E_TYPE",
    );
    has_code(&loop_src("u32", "0", "3", "0", "(< acc i)"), "E_TYPE");
    has_code(&loop_src("u32", "0.0", "3", "0", "acc"), "E_TYPE");
    has_code(&loop_src("u32", "0", "3", "true", "acc"), "E_TYPE");
    has_code(&loop_src("u32", "0", "acc", "0", "acc"), "E_UNBOUND");
    has_code(&loop_src("u32", "0", "3", "i", "acc"), "E_UNBOUND");
    has_code(&loop_src("u32", "0", "3", "0", "(+ acc j)"), "E_UNBOUND");
    has_code(
        "(fn f ((i u32)) -> u32 (cap none) (pre true) (post true) (example (i 1) => 1) (loop_bounded ((i u32) 0 3) ((acc u32) 0) (max_steps 10) (+ acc i)))",
        "E_DUPLICATE_BINDING",
    );
    has_code(
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (loop_bounded ((x u32) 0 3) ((acc u32) 0) (max_steps 10) (+ acc x)))",
        "E_DUPLICATE_BINDING",
    );
    has_code(
        "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (let ((a u32 0)) (loop_bounded ((i u32) 0 n) ((a u32) 0) (max_steps 10) (+ a i))))",
        "E_DUPLICATE_BINDING",
    );
}

#[test]
fn v03_loop_step_purity_and_nesting() {
    has_code(
        "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 2) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (if true (ret 0) (+ acc i))))",
        "E_LOOP_BODY",
    );
    has_code(
        "(fn f ((n u32)) -> u32 (cap fs_read) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (if (file-exists \"x\") (+ acc i) (+ acc 0))))",
        "E_CAP_DENIED",
    );
    has_code(
        "(fn f ((n u32)) -> u32 (cap fs_write) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (if (write-file \"x\" \"y\") (+ acc i) (+ acc 0))))",
        "E_CAP_DENIED",
    );
    let writer = "(fn writer ((p str)) -> bool (cap fs_write) (pre true) (post true) (example (p \"a\") => true) (write-file p \"x\"))\n";
    has_code(
        &format!(
            "{}(fn f ((n u32)) -> u32 (cap fs_write) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (if (call writer \"a\") (+ acc i) (+ acc 0))))",
            writer
        ),
        "E_CAP_DENIED",
    );
    has_code(
        "(fn f ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (loop_bounded ((j u32) 0 1) ((inner u32) 0) (max_steps 2) (+ inner j))))",
        "E_LOOP_BOUND",
    );
    let loop_fn = "(fn has_loop ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((k u32) 0 n) ((s u32) 0) (max_steps 10) (+ s k)))\n";
    let wrapper = "(fn wrapper ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (call has_loop n))\n";
    let outer = "(fn outer ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc (call wrapper i))))";
    has_code(&format!("{}{}{}", loop_fn, wrapper, outer), "E_LOOP_BOUND");
    let direct = "(fn outer ((n u32)) -> u32 (cap none) (pre true) (post true) (example (n 1) => 0) (loop_bounded ((i u32) 0 n) ((acc u32) 0) (max_steps 10) (+ acc (call has_loop i))))";
    has_code(&format!("{}{}", loop_fn, direct), "E_LOOP_BOUND");
    // Top-level call to a loop-bearing function is allowed.
    let top = format!("{}{}", loop_fn, wrapper);
    assert!(prism::compile_source(&top).is_ok());
}
