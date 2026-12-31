use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::v10::ast::Ty;
use prism::v10::check::check_source;
use prism::v10::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn scratch(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prism_r10_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn prism_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn run(cmd: &str, args: &[&str], cwd: &Path) -> Output {
    Command::new(cmd)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {} {:?}: {}", cmd, args, e))
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{} failed\nstdout:\n{}\nstderr:\n{}",
        what,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn check_src(profile: Profile, name: &str, src: &str, libs: Option<&Path>) -> Vec<String> {
    let checked = check_source(profile, src, libs);
    if !checked.diagnostics.is_empty() && name.is_empty() {
        // keep helper signature stable for diagnostics debugging
    }
    checked.diagnostics.into_iter().map(|d| d.code).collect()
}

fn build_cli(
    dir: &Path,
    name: &str,
    src: &str,
    profile: &str,
    target: &str,
    libs: Option<&Path>,
    out: &str,
) -> Output {
    let file = dir.join(name);
    fs::write(&file, src).unwrap();
    let mut args: Vec<String> = vec![
        "build".into(),
        file.to_string_lossy().into_owned(),
        "--profile".into(),
        profile.into(),
        "--target".into(),
        target.into(),
        "-o".into(),
        out.into(),
    ];
    if let Some(l) = libs {
        args.push("--lib-dir".into());
        args.push(l.to_string_lossy().into_owned());
    }
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(prism_bin().to_str().unwrap(), &refs, dir)
}

#[test]
fn r10_taint_interprocedural_fold_and_loop_boundaries() {
    // 1) Three-function return chain: fn1 -> fn2 -> fn3, then tainted return used as write path.
    let chain = r#"
(fn fn3 ((p str)) -> str
  (cap fs_read) (pre true) (post true)
  (example (p "notes/a.txt") => "") (example (p "notes/b.txt") => "")
  (read-file p))
(fn fn2 ((p str)) -> str
  (cap fs_read) (pre true) (post true)
  (example (p "notes/a.txt") => "") (example (p "notes/b.txt") => "")
  (call fn3 p))
(fn fn1 ((p str)) -> str
  (cap fs_read) (pre true) (post true)
  (example (p "notes/a.txt") => "") (example (p "notes/b.txt") => "")
  (call fn2 p))
(fn bad_chain ((p str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "notes/a.txt") => true) (example (p "notes/b.txt") => true)
  (write-file (call fn1 p) "x"))
"#;
    let got = check_src(Profile::V10, "chain", chain, None);
    assert!(got.iter().any(|c| c == "E_TAINT_PATH"), "{:?}", got);

    // 2) Three-function write chain: tainted bool passed into writer that writes under the flag.
    let writer = r#"
(fn sink ((flag bool) (path str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) (path "reports/a.txt") => true)
  (example (flag false) (path "reports/b.txt") => true)
  (if flag (write-file path "x") true))
(fn mid ((flag bool) (path str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) (path "reports/a.txt") => true)
  (example (flag false) (path "reports/b.txt") => true)
  (call sink flag path))
(fn top ((flag bool) (path str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (flag true) (path "reports/a.txt") => true)
  (example (flag false) (path "reports/b.txt") => true)
  (call mid flag path))
(fn bad_writer ((p str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "notes/a.txt") => true) (example (p "notes/b.txt") => true)
  (call top (== (read-file p) "GO") "reports/out.txt"))
"#;
    let got = check_src(Profile::V10, "writer", writer, None);
    assert!(got.iter().any(|c| c == "E_TAINT_IMPLICIT"), "{:?}", got);

    // 3) Tainted accumulator through fold, then used as write path.
    let fold_src = r#"
(fn leak ((p str)) -> str
  (cap fs_read) (pre true) (post true)
  (example (p "notes/a.txt") => "") (example (p "notes/b.txt") => "")
  (read-file p))
(fn keep_acc ((acc str) (x u32)) -> str
  (cap none) (pre true) (post true)
  (example (acc "a") (x 1) => "a") (example (acc "b") (x 2) => "b")
  acc)
(fn bad_fold ((p str) (a (arr u32 4))) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "notes/a.txt") (a (array-cap 4 1 2 3 4)) => true)
  (example (p "notes/b.txt") (a (array-cap 4 1)) => true)
  (let ((acc str (fold keep_acc (call leak p) a)))
    (write-file acc "x")))
"#;
    let got = check_src(Profile::V10, "fold", fold_src, None);
    assert!(got.iter().any(|c| c == "E_TAINT_PATH"), "{:?}", got);

    // 4) Tainted upper bound in loop_bounded -> tainted loop result -> write branch implicit taint.
    let loop_src = r#"
(fn bad_loop_bound ((p str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (p "notes/a.txt") => true) (example (p "notes/b.txt") => true)
  (let ((r bool
      (loop_bounded ((i u32) 0 (if (== (read-file p) "GO") 2 0))
        ((acc bool) false) (max_steps 10)
        (if (== i 0) true acc))))
    (if r (write-file "reports/out.txt" "x") true)))
"#;
    let got = check_src(Profile::V10, "loop", loop_src, None);
    assert!(got.iter().any(|c| c == "E_TAINT_IMPLICIT"), "{:?}", got);
}

#[test]
fn r10_identifier_mangling_collisions_compile() {
    let dir = scratch("names");
    let mut src = String::new();
    for name in [
        "fn",
        "type",
        "struct",
        "impl",
        "a-b",
        "a_b",
        "foo",
        "foo_with_fuel",
    ] {
        src.push_str(&format!(
            "(fn {name} ((x u32)) -> u32\n  (cap none) (pre (<= x 1000)) (post (>= result x))\n  (example (x 1) => 2) (example (x 2) => 3)\n  (+ x 1))\n"
        ));
    }
    src.push_str(
        "(fn calls_all ((x u32)) -> u32\n  (cap none) (pre (<= x 100)) (post true)\n  (example (x 1) => 4) (example (x 2) => 6)\n  (+ (call a-b x) (call a_b x)))\n",
    );
    for (profile, target) in [("sw-gb", "rust-nostd"), ("v10", "rust")] {
        let out_name = format!("names_{}.rs", profile.replace('-', "_"));
        let b = build_cli(&dir, "names.prism", &src, profile, target, None, &out_name);
        assert_ok(&b, &format!("build {}", profile));
        let generated = dir.join(&out_name);
        let lib_out = dir.join(format!("lib_{}.rlib", profile.replace('-', "_")));
        let lib = run(
            "rustc",
            &[
                "--edition",
                "2021",
                "--crate-type",
                "lib",
                "-D",
                "warnings",
                generated.to_str().unwrap(),
                "-o",
                lib_out.to_str().unwrap(),
            ],
            &dir,
        );
        assert_ok(&lib, &format!("rustc lib {}", profile));
        let test_exe = dir.join(format!("tests_{}.exe", profile.replace('-', "_")));
        let t = run(
            "rustc",
            &[
                "--edition",
                "2021",
                "--test",
                "-D",
                "warnings",
                generated.to_str().unwrap(),
                "-o",
                test_exe.to_str().unwrap(),
            ],
            &dir,
        );
        assert_ok(&t, &format!("rustc test {}", profile));
        let r = run(test_exe.to_str().unwrap(), &["--test-threads=1"], &dir);
        assert_ok(&r, &format!("run tests {}", profile));
    }
}

fn parse_rule_names(grammar: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut defs = BTreeSet::new();
    let mut refs = BTreeSet::new();
    for line in grammar.lines() {
        let Some((lhs, rhs)) = line.split_once("::=") else {
            continue;
        };
        let name = lhs.trim();
        if !name.is_empty() {
            defs.insert(name.to_string());
        }
        let mut clean = String::new();
        let mut chars = rhs.chars().peekable();
        let mut in_quote = false;
        let mut in_class = false;
        while let Some(c) = chars.next() {
            if in_quote {
                if c == '\\' {
                    chars.next();
                } else if c == '"' {
                    in_quote = false;
                }
                continue;
            }
            if in_class {
                if c == '\\' {
                    chars.next();
                } else if c == ']' {
                    in_class = false;
                }
                continue;
            }
            match c {
                '"' => in_quote = true,
                '[' => in_class = true,
                _ => clean.push(c),
            }
        }
        let mut tok = String::new();
        let mut toks = Vec::new();
        for ch in clean.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                tok.push(ch);
            } else if !tok.is_empty() {
                toks.push(std::mem::take(&mut tok));
            }
        }
        if !tok.is_empty() {
            toks.push(tok);
        }
        for t in toks {
            if t.starts_with(|c: char| c.is_ascii_lowercase()) {
                refs.insert(t);
            }
        }
    }
    (defs, refs)
}

#[test]
fn r10_sw_gb_gbnf_accepts_use_and_plan_comments() {
    let dir = scratch("gbnf");
    let emit = run(
        prism_bin().to_str().unwrap(),
        &["emit-gbnf", "--profile", "sw-gb"],
        &dir,
    );
    assert_ok(&emit, "emit-gbnf sw-gb");
    let grammar = String::from_utf8_lossy(&emit.stdout).into_owned();
    assert!(grammar.contains("string ::="), "{}", grammar);
    assert!(!grammar.contains("comment ::="), "{}", grammar);
    assert!(grammar.contains("ws ::= [ \\t\\r\\n]*"));
    assert!(grammar.contains("ws1 ::= [ \\t\\r\\n]+"));
    let (defs, refs) = parse_rule_names(&grammar);
    let missing: Vec<&String> = refs.iter().filter(|r| !defs.contains(*r)).collect();
    assert!(missing.is_empty(), "undefined GBNF refs: {:?}", missing);
    assert!(defs.contains("string") && !defs.contains("comment"));

    let module = r#"; plan: parse a module with stdlib import
; plan: comments and use-decl must be covered by sw-gb GBNF
(use "math" (clamp_i64))
(fn bounded ((x i64)) -> i64
  (cap none)
  (pre (<= -1000 x)) (post (and (>= result 0) (<= result 100)))
  (example (x 5) => 5) (example (x -2) => 0)
  (call clamp_i64 x 0 100))
"#;
    let file = dir.join("use.prism");
    fs::write(&file, module).unwrap();
    let lib = repo().join("stdlib");
    let out = run(
        prism_bin().to_str().unwrap(),
        &[
            "check",
            file.to_str().unwrap(),
            "--profile",
            "sw-gb",
            "--lib-dir",
            lib.to_str().unwrap(),
            "--diag-mode",
            "compact",
        ],
        &dir,
    );
    assert_ok(&out, "check sw-gb use + plan comments");
    let parsed: serde_json_lite::Value =
        serde_json_lite::parse(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(parsed.field("status"), "ok");
}

// Tiny JSON status extractor to avoid external crates in tests.
mod serde_json_lite {
    pub struct Value(String);
    pub fn parse(s: &str) -> Value {
        Value(s.to_string())
    }
    impl Value {
        pub fn field(&self, key: &str) -> String {
            let pat = format!("\"{}\":\"", key);
            if let Some(pos) = self.0.find(&pat) {
                let rest = &self.0[pos + pat.len()..];
                if let Some(end) = rest.find('"') {
                    return rest[..end].to_string();
                }
            }
            String::new()
        }
    }
}

#[test]
fn r10_stack_alignment_and_boundary_budget() {
    assert_eq!(
        Ty::Bytes {
            cap: 100,
            explicit: false
        }
        .size_bytes(),
        108
    );
    assert_eq!(Ty::Arr(Box::new(Ty::U64), 1024).size_bytes(), 1024 * 8 + 12);
    assert_eq!(Ty::Arr(Box::new(Ty::U8), 7).size_bytes(), 7 + 12);

    let ok = r#"
(fn boundary_ok ((b (bytes 32630))) -> u32
  (cap none) (pre true) (post (<= result 32630))
  (example (b b"OK") => 2) (example (b b"") => 0)
  (bytes-len b))
"#;
    let bad = r#"
(fn boundary_bad ((b (bytes 32631))) -> u32
  (cap none) (pre true) (post (<= result 32631))
  (example (b b"OK") => 2) (example (b b"") => 0)
  (bytes-len b))
"#;
    let got_ok = check_src(Profile::SwGb, "align_ok", ok, None);
    assert!(
        !got_ok.iter().any(|c| c == "E_STACK_BUDGET"),
        "{:?}",
        got_ok
    );
    let got_bad = check_src(Profile::SwGb, "align_bad", bad, None);
    assert!(
        got_bad.iter().any(|c| c == "E_STACK_BUDGET"),
        "{:?}",
        got_bad
    );
}

#[test]
fn r10_loop_r14_rejects_io_ret_nested_and_loop_calls() {
    let ret_in_step = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 10)
    (ret x)))
"#;
    assert!(check_src(Profile::V10, "ret_step", ret_in_step, None)
        .iter()
        .any(|c| c == "E_LOOP_BODY"));

    let nested = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 10)
    (loop_bounded ((j u32) 0 1) ((acc2 u32) 0) (max_steps 5) (+ acc2 1))))
"#;
    assert!(check_src(Profile::V10, "nested", nested, None)
        .iter()
        .any(|c| c == "E_LOOP_BOUND"));

    let io_in_step = r#"
(fn f ((x u32)) -> u32
  (cap fs_read) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((r u32
      (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 10)
        (if (== (read-file "notes/a.txt") "GO") (+ acc 1) acc))))
    x))
"#;
    assert!(check_src(Profile::V10, "io_step", io_in_step, None)
        .iter()
        .any(|c| c == "E_CAP_DENIED"));

    let loop_callee = r#"
(fn helper ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (loop_bounded ((j u32) 0 2) ((a u32) 0) (max_steps 10) (+ a 1)))
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 10)
    (call helper acc)))
"#;
    assert!(check_src(Profile::V10, "loop_call", loop_callee, None)
        .iter()
        .any(|c| c == "E_LOOP_BOUND"));
}
