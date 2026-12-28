//! Integration tests for v0.7 Poka-Yoke guards, backup/undo and the Rust std MCP server.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use common::{root, tmp_path};
use prism::mcp_json::{self, Json};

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
    let dir = tmp_path(&format!("v07_{}", name));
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

fn count_run_dirs(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path().is_dir() && e.file_name().to_string_lossy().starts_with("run-")
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn v07_taint_implicit_flow_rejects_writes_in_tainted_if_branches() {
    let src = r#"
(fn f () -> bool
  (cap fs_write)
  (pre true) (post true) (example => true)
  (let ((flag bool (== (read-file "notes/in.txt") "go")))
    (if flag (write-file "notes/a.txt" "x") (append-file "notes/b.txt" "y"))))
"#;
    let errs = match prism::compile_source(src) {
        Ok(_) => panic!("implicit taint flow must be rejected"),
        Err(e) => e,
    };
    let implicit: Vec<_> = errs
        .iter()
        .filter(|e| e.code == "E_TAINT_IMPLICIT")
        .collect();
    assert_eq!(implicit.len(), 2, "{:?}", errs);
    assert!(implicit.iter().all(|e| e.message.contains("Implicit flow")));

    let safe = r#"
(fn f ((flag bool)) -> bool
  (cap fs_write)
  (pre true) (post true) (example (flag true) => true)
  (if flag (write-file "notes/a.txt" "x") (append-file "notes/b.txt" "y")))
"#;
    assert!(prism::compile_source(safe).is_ok());
    let read_only = r#"
(fn f () -> i64
  (cap fs_read)
  (pre true) (post true) (example => 1)
  (if (== (read-file "notes/in.txt") "go") 1 2))
"#;
    assert!(prism::compile_source(read_only).is_ok());
}

#[test]
fn v07_cli_and_mcp_block_unsafe_sandbox_directories() {
    let good = workdir("safe_sandbox");
    let bad_env = workdir("bad_env");
    fs::write(bad_env.join(".env"), "SECRET=1\n").unwrap();
    let bad_ssh = workdir("bad_ssh");
    fs::create_dir_all(bad_ssh.join(".ssh")).unwrap();
    let bad_pem = workdir("bad_pem");
    fs::write(bad_pem.join("key.pem"), "pem").unwrap();
    let source = root().join("examples").join("accuracy.prism");
    let src = source.to_string_lossy().into_owned();
    for bad in [&bad_env, &bad_ssh, &bad_pem] {
        let out = run_prism(
            &root(),
            &["check", &src, "--sandbox", bad.to_str().unwrap()],
        );
        assert_eq!(out.status.code(), Some(2));
        assert!(combined(&out).contains("E_SANDBOX"), "{}", combined(&out));
    }
    let ok = run_prism(
        &root(),
        &["check", &src, "--sandbox", good.to_str().unwrap()],
    );
    assert_eq!(ok.status.code(), Some(0), "{}", combined(&ok));

    let root_dir = if cfg!(windows) { "C:\\" } else { "/" };
    let out = run_prism(&root(), &["check", &src, "--sandbox", root_dir]);
    assert_eq!(out.status.code(), Some(2));
    assert!(combined(&out).contains("E_SANDBOX"));
    if cfg!(windows) {
        let win = Path::new("C:\\Windows");
        if win.is_dir() {
            let out = run_prism(&root(), &["check", &src, "--sandbox", "C:\\Windows"]);
            assert_eq!(out.status.code(), Some(2));
            assert!(combined(&out).contains("E_SANDBOX"));
        }
    }

    for bad in [&bad_env, &bad_ssh, &bad_pem] {
        let out = Command::new(mcp_bin())
            .args(["--sandbox", bad.to_str().unwrap()])
            .stdin(Stdio::null())
            .output()
            .expect("run prism-mcp");
        assert!(!out.status.success());
        assert!(combined(&out).contains("E_SANDBOX"), "{}", combined(&out));
    }
}

#[test]
fn v07_protected_files_and_undo_snapshots() {
    let dir = workdir("undo");
    let src = root().join("examples").join("accuracy.prism");
    fs::copy(&src, dir.join("accuracy.prism")).unwrap();
    fs::write(dir.join("Cargo.toml"), "KEEP_CARGO\n").unwrap();
    fs::write(dir.join("out.py"), "OLD_OUT\n").unwrap();

    let protected = run_prism(&dir, &["build", "accuracy.prism", "-o", "Cargo.toml"]);
    assert_eq!(protected.status.code(), Some(2), "{}", combined(&protected));
    assert!(combined(&protected).contains("E_PROTECTED_PATH"));
    assert_eq!(
        fs::read_to_string(dir.join("Cargo.toml")).unwrap(),
        "KEEP_CARGO\n"
    );

    let protected_env = run_prism(&dir, &["build", "accuracy.prism", "-o", ".env"]);
    assert_eq!(protected_env.status.code(), Some(2));
    assert!(combined(&protected_env).contains("E_PROTECTED_PATH"));
    assert!(!dir.join(".env").exists());

    for guarded in [
        ".git/config",
        "package.json",
        ".ssh/id_rsa",
        "certs/key.pem",
    ] {
        let out = run_prism(&dir, &["build", "accuracy.prism", "-o", guarded]);
        assert_eq!(out.status.code(), Some(2), "{guarded}: {}", combined(&out));
        assert!(combined(&out).contains("E_PROTECTED_PATH"), "{guarded}");
    }

    let built = run_prism(
        &dir,
        &[
            "build",
            "accuracy.prism",
            "-o",
            "out.py",
            "--target",
            "python",
        ],
    );
    assert_eq!(built.status.code(), Some(0), "{}", combined(&built));
    assert!(fs::read_to_string(dir.join("out.py"))
        .unwrap()
        .contains("Generated by Prism-IR"));
    assert!(dir.join("out.py.manifest.json").is_file());
    assert_eq!(count_run_dirs(&dir.join(".prism_backup")), 1);

    let undone = run_prism(&dir, &["undo"]);
    assert_eq!(undone.status.code(), Some(0), "{}", combined(&undone));
    assert_eq!(fs::read_to_string(dir.join("out.py")).unwrap(), "OLD_OUT\n");
    assert!(!dir.join("out.py.manifest.json").exists());

    for _ in 0..12 {
        let b = run_prism(
            &dir,
            &[
                "build",
                "accuracy.prism",
                "-o",
                "out.py",
                "--target",
                "python",
            ],
        );
        assert_eq!(b.status.code(), Some(0), "{}", combined(&b));
    }
    let runs = count_run_dirs(&dir.join(".prism_backup"));
    assert_eq!(runs, 10, "backup must keep only the last 10 runs");
    let undo2 = run_prism(&dir, &["undo"]);
    assert_eq!(undo2.status.code(), Some(0), "{}", combined(&undo2));
    assert_eq!(count_run_dirs(&dir.join(".prism_backup")), 9);
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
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
        McpClient {
            child,
            stdin,
            stdout,
        }
    }

    fn send_raw(&mut self, line: &str) {
        writeln!(self.stdin, "{}", line).unwrap();
        self.stdin.flush().unwrap();
    }

    fn send(&mut self, j: Json) -> Json {
        self.send_raw(&mcp_json::to_string(&j));
        self.recv()
    }

    fn recv(&mut self) -> Json {
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read MCP response");
        assert!(!line.trim().is_empty(), "empty MCP response");
        mcp_json::parse(line.trim()).expect("valid JSON response")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

fn req(id: i64, method: &str, params: Json) -> Json {
    mcp_json::obj(vec![
        ("jsonrpc", mcp_json::s("2.0")),
        ("id", Json::Num(id.to_string())),
        ("method", mcp_json::s(method)),
        ("params", params),
    ])
}

fn content_text(resp: &Json) -> String {
    resp.get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

#[test]
fn v07_mcp_jsonrpc_initialize_list_and_tool_calls() {
    let sandbox = workdir("mcp_sandbox");
    let mut c = McpClient::start(&sandbox);

    let init = c.send(req(
        1,
        "initialize",
        mcp_json::obj(vec![("protocolVersion", mcp_json::s("2025-06-18"))]),
    ));
    let init_res = init.get("result").expect("initialize result");
    assert_eq!(
        init_res.get("protocolVersion").and_then(Json::as_str),
        Some("2025-06-18")
    );
    assert_eq!(
        init_res
            .get("serverInfo")
            .and_then(|x| x.get("name"))
            .and_then(Json::as_str),
        Some("prism-mcp")
    );
    c.send_raw("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}");

    let list = c.send(req(2, "tools/list", mcp_json::obj(vec![])));
    let names: Vec<String> = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| t.get("name").and_then(Json::as_str).map(String::from))
        .collect();
    assert!(names.contains(&"prism_run".to_string()), "{:?}", names);
    assert!(
        names.contains(&"prism_inspect_map".to_string()),
        "{:?}",
        names
    );

    let code = "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))";
    let run = c.send(req(
        3,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("prism_run")),
            (
                "arguments",
                mcp_json::obj(vec![("code", mcp_json::s(code))]),
            ),
        ]),
    ));
    let run_res = run.get("result").expect("run result");
    assert_eq!(
        run_res.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        content_text(&run)
    );
    let sc = run_res
        .get("structuredContent")
        .expect("run structuredContent");
    assert_eq!(sc.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(sc.get("target").and_then(Json::as_str), Some("python"));
    let ex = sc.get("explain").expect("explain summary");
    assert_eq!(
        ex.get("rules_total").and_then(|v| match v {
            Json::Num(s) => Some(s.as_str()),
            _ => None,
        }),
        Some("22")
    );
    assert_eq!(
        ex.get("rules_passed").and_then(|v| match v {
            Json::Num(s) => Some(s.as_str()),
            _ => None,
        }),
        Some("22")
    );
    assert!(mcp_json::parse(&content_text(&run)).is_ok());

    let rust_run = c.send(req(
        4,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("prism_run")),
            (
                "arguments",
                mcp_json::obj(vec![
                    ("code", mcp_json::s("(fn g ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 2) => 3) (+ x 1))")),
                    ("target", mcp_json::s("rust")),
                ]),
            ),
        ]),
    ));
    assert_eq!(
        rust_run
            .get("result")
            .and_then(|r| r.get("isError"))
            .and_then(Json::as_bool),
        Some(false),
        "{}",
        content_text(&rust_run)
    );
    assert_eq!(
        rust_run
            .get("result")
            .and_then(|r| r.get("structuredContent"))
            .and_then(|s| s.get("target"))
            .and_then(Json::as_str),
        Some("rust")
    );

    let bad = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (== (read-file "a.txt") "x") (write-file "a.txt" "y") (append-file "b.txt" "z")))"#;
    let taint = c.send(req(
        5,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("prism_run")),
            ("arguments", mcp_json::obj(vec![("code", mcp_json::s(bad))])),
        ]),
    ));
    let taint_res = taint.get("result").expect("taint result");
    assert_eq!(taint_res.get("isError").and_then(Json::as_bool), Some(true));
    let taint_sc = taint_res
        .get("structuredContent")
        .expect("taint structured");
    let first_err = taint_sc
        .get("errors")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .expect("error object");
    assert_eq!(
        first_err.get("code").and_then(Json::as_str),
        Some("E_TAINT_IMPLICIT")
    );
    assert!(taint_sc
        .get("repair_rules")
        .and_then(Json::as_str)
        .unwrap_or("")
        .contains("EXACT expected_report path"));

    let map = c.send(req(
        6,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("prism_inspect_map")),
            (
                "arguments",
                mcp_json::obj(vec![
                    ("code", mcp_json::s(code)),
                    ("format", mcp_json::s("mermaid")),
                ]),
            ),
        ]),
    ));
    let map_res = map.get("result").expect("map result");
    assert_eq!(map_res.get("isError").and_then(Json::as_bool), Some(false));
    let map_text = content_text(&map);
    assert!(map_text.contains("flowchart LR"), "{}", map_text);
    assert!(map_text.contains("fuel"), "{}", map_text);
    let map_sc = map_res.get("structuredContent").expect("map structured");
    assert_eq!(
        map_sc
            .get("fuel")
            .and_then(|f| f.get("default"))
            .and_then(|v| match v {
                Json::Num(s) => Some(s.as_str()),
                _ => None,
            }),
        Some("100000")
    );
    assert_eq!(
        map_sc
            .get("capability_counts")
            .and_then(|c| c.get("none"))
            .and_then(|v| match v {
                Json::Num(s) => Some(s.as_str()),
                _ => None,
            }),
        Some("1")
    );
    assert_eq!(
        map_sc
            .get("contracts")
            .and_then(|c| c.get("pre"))
            .and_then(|v| match v {
                Json::Num(s) => Some(s.as_str()),
                _ => None,
            }),
        Some("1")
    );

    let map_json = c.send(req(
        7,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("prism_inspect_map")),
            (
                "arguments",
                mcp_json::obj(vec![
                    ("code", mcp_json::s(code)),
                    ("format", mcp_json::s("json")),
                ]),
            ),
        ]),
    ));
    let json_text = content_text(&map_json);
    let parsed = mcp_json::parse(&json_text).expect("map json text");
    assert_eq!(
        parsed.get("schema").and_then(Json::as_str),
        Some("prism.map/1")
    );
    assert!(parsed.get("fuel").is_some());

    let unknown = c.send(req(
        8,
        "tools/call",
        mcp_json::obj(vec![
            ("name", mcp_json::s("nope")),
            ("arguments", mcp_json::obj(vec![])),
        ]),
    ));
    assert_eq!(
        unknown
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(|v| match v {
                Json::Num(s) => Some(s.as_str()),
                _ => None,
            }),
        Some("-32602")
    );
    let bad_method = c.send(req(9, "no/such", mcp_json::obj(vec![])));
    assert_eq!(
        bad_method
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(|v| match v {
                Json::Num(s) => Some(s.as_str()),
                _ => None,
            }),
        Some("-32601")
    );

    c.finish();
    let _ = fs::remove_dir_all(&sandbox);
}
