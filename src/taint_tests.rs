use super::*;
use crate::lexer::lex;
use crate::parser::parse;

fn compile_codes(src: &str) -> Vec<String> {
    let r = lex(src);
    let (mut m, _) = parse(&r.tokens);
    let _ = crate::types::check(&mut m);
    let prog = Program {
        main: m,
        libs: Vec::new(),
    };
    check(&prog).into_iter().map(|d| d.code).collect()
}

#[test]
fn flags_read_file_taint_in_paths_and_allows_content() {
    let bad = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file (read-file "notes/out.txt") "x"))"#;
    assert_eq!(compile_codes(bad), vec!["E_TAINT_PATH"]);
    let ok = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" (read-file "notes/in.txt")))"#;
    assert!(compile_codes(ok).is_empty());
    let implicit = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (== (read-file "notes/in.txt") "go") (write-file "notes/a.txt" "x") (append-file "notes/b.txt" "y")))"#;
    let codes = compile_codes(implicit);
    assert!(codes.iter().any(|c| c == "E_TAINT_IMPLICIT"), "{:?}", codes);
}

#[test]
fn flags_sequenced_implicit_flows() {
    let cases = [
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (or (== (read-file "notes/in.txt") "go") (write-file "notes/out.txt" "x")))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (let ((x bool (if (== (read-file "notes/in.txt") "go") (ret true) false))) (write-file "notes/out.txt" "x")))"#,
        r#"(fn w () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" "x")) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (== (read-file "notes/in.txt") "go") (call w) true))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (let ((x i64 (loop_bounded ((i i64) 0 (if (== (read-file "notes/in.txt") "go") 2 1)) ((acc i64) 0) (max_steps 5) (+ acc 1)))) (if (== x 2) (write-file "notes/out.txt" "x") true)))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (file-exists "notes/in.txt") (write-file "notes/out.txt" "x") true))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (write-file "notes/a.txt" (read-file "notes/in.txt")) (write-file "notes/b.txt" "x") true))"#,
    ];
    for src in cases {
        let codes = compile_codes(src);
        assert!(
            codes.iter().any(|c| c == "E_TAINT_IMPLICIT"),
            "{} -> {:?}",
            src,
            codes
        );
    }
}
