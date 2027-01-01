//! Round 5 hardening regression tests for Prism-IR v0.8 (RT21/22/25/28/30/33).
//!
//! Covers implicit taint through `if` values, Rust/Python sandbox path parity,
//! Windows reserved device names, MCP invalid-UTF-8 survival, undo payload quotas
//! and atomic snapshot run allocation.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use common::{root, tmp_path};
use prism::diagnostics::DiagMode;
use prism::mcp_json::{self, n, obj, s, Json};
use prism::Backend;

fn prism_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn mcp_bin() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_prism-mcp") {
        return PathBuf::from(p);
    }
    root().join("target").join("debug").join(if cfg!(windows) {
        "prism-mcp.exe"
    } else {
        "prism-mcp"
    })
}

fn workdir(name: &str) -> PathBuf {
    let dir = tmp_path(&format!("v08_r5_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_prism(cwd: &Path, args: &[&str]) -> Output {
    Command::new(prism_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run prism")
}

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn hex_path(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}

fn forged_run(proj: &Path, meta: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let run = proj.join(".prism_backup").join("run-00000001");
    let _ = fs::remove_dir_all(&run);
    fs::create_dir_all(&run).unwrap();
    for (name, bytes) in files {
        fs::write(run.join(name), bytes).unwrap();
    }
    fs::write(run.join("meta.txt"), meta).unwrap();
    run
}

fn is_error(result: &Json) -> bool {
    result
        .get("isError")
        .and_then(Json::as_bool)
        .unwrap_or(false)
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpClient {
    fn start(sandbox: &Path) -> Self {
        let mut child = Command::new(mcp_bin())
            .args(["--sandbox", sandbox.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn prism-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = McpClient {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        let init = client.request(
            "initialize",
            obj(vec![("protocolVersion", s("2025-06-18"))]),
        );
        assert!(
            init.get("result").is_some(),
            "{}",
            mcp_json::to_string(&init)
        );
        client.notify("notifications/initialized");
        client
    }

    fn notify(&mut self, method: &str) {
        writeln!(
            self.stdin,
            "{}",
            mcp_json::to_string(&obj(vec![("jsonrpc", s("2.0")), ("method", s(method))]))
        )
        .unwrap();
        self.stdin.flush().unwrap();
    }

    fn read_response(&mut self) -> Json {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert!(!line.trim().is_empty(), "empty MCP response");
        mcp_json::parse(line.trim()).expect("valid MCP JSON")
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let msg = obj(vec![
            ("jsonrpc", s("2.0")),
            ("id", n(self.next_id)),
            ("method", s(method)),
            ("params", params),
        ]);
        writeln!(self.stdin, "{}", mcp_json::to_string(&msg)).unwrap();
        self.stdin.flush().unwrap();
        self.read_response()
    }

    fn call_tool(&mut self, name: &str, arguments: Json) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", arguments)]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn finish(mut self) -> Option<i32> {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        status.code()
    }
}

#[test]
fn v08_round5_taint_implicit_flow_through_if_value_is_rejected() {
    let cases = [
        (
            "direct",
            r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file (if (== (read-file "in.txt") "go") "a.txt" "b.txt") "x"))"#,
        ),
        (
            "let",
            r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (let ((p str (if (== (read-file "in.txt") "go") "a.txt" "b.txt"))) (write-file p "x")))"#,
        ),
        (
            "and",
            r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file (if (and (== (read-file "in.txt") "go") true) "a.txt" "b.txt") "x"))"#,
        ),
        (
            "or",
            r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file (if (or (== (read-file "in.txt") "go") false) "a.txt" "b.txt") "x"))"#,
        ),
        (
            "nested_if",
            r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file (if true (if (== (read-file "in.txt") "go") "a.txt" "b.txt") "c.txt") "x"))"#,
        ),
        (
            "helper_return",
            r#"(fn choose () -> str
  (cap fs_read) (pre true) (post true) (example => "a.txt")
  (if (== (read-file "in.txt") "go") "a.txt" "b.txt"))
(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file (call choose) "x"))"#,
        ),
    ];
    for (label, src) in cases {
        let errs = prism::check_source(src).expect_err(label);
        assert!(
            errs.iter()
                .any(|e| e.code == "E_TAINT_PATH" || e.code == "E_TAINT_IMPLICIT"),
            "{}: expected taint diagnostic, got {:?}",
            label,
            errs.iter().map(|e| &e.code).collect::<Vec<_>>()
        );
        for target in [Backend::Rust, Backend::Python] {
            let errs = prism::compile_source_with_target(src, None, DiagMode::Compact, target)
                .expect_err(label);
            assert!(
                errs.iter()
                    .any(|e| e.code == "E_TAINT_PATH" || e.code == "E_TAINT_IMPLICIT"),
                "{} ({:?}): expected taint diagnostic, got {:?}",
                label,
                target,
                errs.iter().map(|e| &e.code).collect::<Vec<_>>()
            );
        }
    }

    let branch_sink = r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (if (== (read-file "in.txt") "go")
    (write-file "a.txt" "x")
    (write-file "b.txt" "y")))"#;
    let errs = prism::check_source(branch_sink).expect_err("implicit branch sink");
    assert!(errs.iter().filter(|e| e.code == "E_TAINT_IMPLICIT").count() == 2);

    let safe_content = r#"(fn main () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file "notes/out.txt" (read-file "notes/in.txt")))"#;
    assert!(prism::compile_source(safe_content).is_ok());

    let pure_tainted_if = r#"(fn pick () -> i64
  (cap fs_read) (pre true) (post true) (example => 1)
  (if (== (read-file "notes/in.txt") "go") 1 2))"#;
    assert!(prism::compile_source(pure_tainted_if).is_ok());
}

fn prism_str(path: &str) -> String {
    path.replace('\\', "\\\\")
}

#[test]
fn v08_round5_runtime_sandbox_path_parity_rejects_exotic_and_reserved() {
    let bad_paths = [
        r"Cargo.toml:Zone.Identifier",
        "new.txt:stream",
        r"notes\bad3.txt",
        "./bad4.txt",
        r"sub\bad3.txt",
        "sub/../bad5.txt",
        "sub/./bad1.txt",
        "sub//bad2.txt",
        "C:/bad7.txt",
        "/bad8.txt",
        "bad9.txt/",
        "../bad6.txt",
        "bad10.txt.",
        "bad11.txt ",
        "NUL",
        "CON",
        "AUX",
        "PRN",
        "COM1",
        "LPT1",
        "sub/NUL",
        "sub/CON",
        "NUL.txt",
        "nul.txt",
        "COM9.log",
        "LPT1.txt",
    ];
    let mut write_examples = String::new();
    let mut read_examples = String::new();
    for p in bad_paths {
        let escaped = prism_str(p);
        write_examples.push_str(&format!("    (example (p \"{}\") => false)\n", escaped));
        read_examples.push_str(&format!("    (example (p \"{}\") => \"\")\n", escaped));
    }
    let src = format!(
        "(fn bad_w ((p str)) -> bool\n  (cap fs_write) (pre true) (post true)\n{}  (write-file p \"x\"))\n\
         (fn bad_r ((p str)) -> str\n  (cap fs_read) (pre true) (post true)\n{}  (read-file p))\n\
         (fn write_notes () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"notes/out.txt\" \"ok\"))\n\
         (fn write_sub () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"sub/x.txt\" \"ok\"))\n\
         (fn write_a () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"a.txt\" \"ok\"))\n\
         (fn write_console () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"console.txt\" \"ok\"))\n\
         (fn write_null () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"null.txt\" \"ok\"))\n",
        write_examples, read_examples
    );
    let base = workdir("runtime_parity");
    let sandbox = base.join("sandbox");
    fs::create_dir_all(&sandbox).unwrap();
    let mut client = McpClient::start(&sandbox);
    for target in ["rust", "python"] {
        let res = client.call_tool(
            "prism_run",
            obj(vec![("code", s(&src)), ("target", s(target))]),
        );
        assert!(
            !is_error(&res),
            "{} runtime path contract failed: {}",
            target,
            mcp_json::to_string(&res)
        );
        let ok = res
            .get("structuredContent")
            .and_then(|sc| sc.get("ok"))
            .and_then(Json::as_bool);
        assert_eq!(ok, Some(true), "{} runtime examples must pass", target);
    }
    assert_eq!(client.finish(), Some(0));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_round5_reserved_names_rejected_in_outputs_and_undo() {
    let base = workdir("reserved_outputs");
    let proj = base.join("proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("hello.prism"), "HELLO").unwrap();
    let hello = "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)\n";
    fs::write(proj.join("hello.prism"), hello).unwrap();
    fs::write(proj.join("Cargo.toml"), "SENTINEL CARGO\n").unwrap();
    let reserved = [
        "CON", "NUL", "AUX", "PRN", "COM1", "LPT1", "nul.txt", "sub/NUL", "sub/CON", "COM9.log",
        "LPT1.txt",
    ];
    for name in reserved {
        let out = run_prism(&proj, &["build", "hello.prism", "-o", name]);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(2), "{}: {}", name, text);
        assert!(text.contains("E_PROTECTED_PATH"), "{}: {}", name, text);
        assert!(
            !proj.join(".prism_backup").exists(),
            "{}: rejected output must not snapshot",
            name
        );
        let leaf = name.rsplit('/').next().unwrap();
        assert!(
            !proj.join(leaf).exists(),
            "{}: literal reserved file must not be created",
            name
        );
    }
    assert_eq!(
        fs::read_to_string(proj.join("Cargo.toml")).unwrap(),
        "SENTINEL CARGO\n"
    );

    for (idx, name) in ["console.txt", "null.txt"].iter().enumerate() {
        let dir = base.join(format!("ok_{}", idx));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.prism"), hello).unwrap();
        let out = run_prism(&dir, &["build", "a.prism", "-o", name]);
        assert_eq!(out.status.code(), Some(0), "{}: {}", name, combined(&out));
        assert!(dir.join(name).is_file(), "{} must be a normal output", name);
    }

    for target in ["NUL", "CON", "AUX.txt", "COM1", "LPT1.log", "sub/NUL"] {
        let dir = base.join(format!("undo_{}", target.replace(['.', '/'], "_")));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.toml"), "SENTINEL CARGO\n").unwrap();
        let meta = format!("1\t0\t{}\n", hex_path(target));
        let run = forged_run(&dir, &meta, &[("file-0", b"EVIL")]);
        let out = run_prism(&dir, &["undo"]);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(1), "{}: {}", target, text);
        assert!(text.contains("E_UNDO"), "{}: {}", target, text);
        assert!(
            run.exists(),
            "{}: rejected snapshot must be preserved",
            target
        );
        assert_eq!(
            fs::read_to_string(dir.join("Cargo.toml")).unwrap(),
            "SENTINEL CARGO\n"
        );
        if !target.contains('/') {
            assert!(!dir.join(target).exists(), "{} must not be created", target);
        }
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_round5_mcp_survives_invalid_utf8_and_continues() {
    let base = workdir("mcp_utf8");
    let sandbox = base.join("sandbox");
    fs::create_dir_all(&sandbox).unwrap();
    let mut client = McpClient::start(&sandbox);

    client.stdin.write_all(b"\xff\xfe\n").unwrap();
    client.stdin.flush().unwrap();
    let parse_err = client.read_response();
    assert_eq!(
        parse_err.get("id"),
        Some(&Json::Null),
        "{}",
        mcp_json::to_string(&parse_err)
    );
    assert!(
        matches!(
            parse_err.get("error").and_then(|e| e.get("code")),
            Some(Json::Num(code)) if code == "-32700"
        ),
        "{}",
        mcp_json::to_string(&parse_err)
    );

    client
        .stdin
        .write_all(
            b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\",\"params\":{\"x\":\"\xff\"}}\n",
        )
        .unwrap();
    client.stdin.flush().unwrap();
    let parse_err2 = client.read_response();
    assert!(
        matches!(
            parse_err2.get("error").and_then(|e| e.get("code")),
            Some(Json::Num(code)) if code == "-32700"
        ),
        "{}",
        mcp_json::to_string(&parse_err2)
    );

    client.stdin.write_all(b"\n\n   \n").unwrap();
    client.stdin.flush().unwrap();
    let ping = client.request("ping", obj(vec![]));
    assert!(
        ping.get("result").is_some(),
        "{}",
        mcp_json::to_string(&ping)
    );

    let code =
        "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))";
    let run = client.call_tool(
        "prism_run",
        obj(vec![("code", s(code)), ("target", s("python"))]),
    );
    assert!(!is_error(&run), "{}", mcp_json::to_string(&run));
    assert_eq!(client.finish(), Some(0));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_round5_undo_rejects_oversized_payloads_and_many_entries() {
    let base = workdir("undo_limits");
    let payload_limit = 16 * 1024 * 1024u64;
    let dir = base.join("single_oversized");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("out.txt"), "OLD\n").unwrap();
    let meta = format!("1\t0\t{}\n", hex_path("out.txt"));
    let run = forged_run(&dir, &meta, &[]);
    let file = fs::File::create(run.join("file-0")).unwrap();
    file.set_len(payload_limit + 1).unwrap();
    drop(file);
    let out = run_prism(&dir, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert_eq!(fs::read_to_string(dir.join("out.txt")).unwrap(), "OLD\n");
    assert!(run.exists(), "oversized snapshot must not be consumed");

    let dir_total = base.join("total_oversized");
    fs::create_dir_all(&dir_total).unwrap();
    let mut meta_total = String::new();
    let mut files_total = Vec::new();
    for i in 0..3 {
        let rel = format!("t{}.txt", i);
        meta_total.push_str(&format!("1\t{}\t{}\n", i, hex_path(&rel)));
        files_total.push((format!("file-{}", i), 12 * 1024 * 1024u64));
    }
    let meta_total_ref = meta_total.as_str();
    let _ = forged_run(&dir_total, meta_total_ref, &[]);
    let run_total = dir_total.join(".prism_backup").join("run-00000001");
    for (name, size) in &files_total {
        let file = fs::File::create(run_total.join(name)).unwrap();
        file.set_len(*size).unwrap();
    }
    let out = run_prism(&dir_total, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert!(!dir_total.join("t0.txt").exists());

    let dir_many = base.join("many_entries");
    fs::create_dir_all(&dir_many).unwrap();
    let mut meta_many = String::new();
    for i in 0..65 {
        let rel = format!("m{}.txt", i);
        meta_many.push_str(&format!("1\t{}\t{}\n", i, hex_path(&rel)));
    }
    let run_many = forged_run(&dir_many, &meta_many, &[]);
    for i in 0..65 {
        fs::write(run_many.join(format!("file-{}", i)), b"x").unwrap();
    }
    let out = run_prism(&dir_many, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert!(!dir_many.join("m0.txt").exists());
    assert!(run_many.exists());

    let dir_gap = base.join("non_contiguous");
    fs::create_dir_all(&dir_gap).unwrap();
    let meta_gap = format!(
        "1\t0\t{}\n1\t5\t{}\n",
        hex_path("g0.txt"),
        hex_path("g5.txt")
    );
    let run_gap = forged_run(&dir_gap, &meta_gap, &[("file-0", b"a"), ("file-5", b"b")]);
    let out = run_prism(&dir_gap, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert!(!dir_gap.join("g0.txt").exists());
    assert!(run_gap.exists());

    let legit = base.join("legit");
    fs::create_dir_all(&legit).unwrap();
    fs::write(
        legit.join("a.prism"),
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)\n",
    )
    .unwrap();
    fs::write(legit.join("out.txt"), "OLD_OUT\n").unwrap();
    let built = run_prism(&legit, &["build", "a.prism", "-o", "out.txt"]);
    assert_eq!(built.status.code(), Some(0), "{}", combined(&built));
    let undone = run_prism(&legit, &["undo"]);
    assert_eq!(undone.status.code(), Some(0), "{}", combined(&undone));
    assert_eq!(
        fs::read_to_string(legit.join("out.txt")).unwrap(),
        "OLD_OUT\n"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_round5_concurrent_builds_allocate_unique_snapshot_runs() {
    let dir = workdir("snapshot_race");
    fs::write(
        dir.join("hello.prism"),
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)\n",
    )
    .unwrap();
    let mut children = Vec::new();
    for i in 0..8 {
        let out_name = format!("out{}.rs", i);
        let child = Command::new(prism_bin())
            .args(["build", "hello.prism", "-o", &out_name])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn concurrent build");
        children.push((out_name, child));
    }
    for (out_name, child) in children {
        let out = child.wait_with_output().expect("wait concurrent build");
        assert!(
            out.status.success(),
            "{} failed: {}{}",
            out_name,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(dir.join(&out_name).is_file(), "{} missing", out_name);
    }
    let backup = dir.join(".prism_backup");
    let names: BTreeSet<String> = fs::read_dir(&backup)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("run-"))
        .collect();
    assert_eq!(
        names.len(),
        8,
        "each build must get a unique run dir: {:?}",
        names
    );
    let registry = fs::read_to_string(backup.join("registry.txt")).unwrap();
    assert_eq!(registry.lines().count(), 8, "registry: {}", registry);
    for name in &names {
        assert!(
            registry
                .lines()
                .any(|line| line.starts_with(&format!("{}\t", name))),
            "registry missing {}: {}",
            name,
            registry
        );
    }
    for name in &names {
        assert!(name.starts_with("run-") && name.len() == 12, "{}", name);
        assert!(
            backup.join(name).join("meta.txt").is_file(),
            "{} must contain metadata",
            name
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
