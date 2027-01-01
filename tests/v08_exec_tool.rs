//! Integration tests for v0.8 Safe-by-Default `prism_exec_tool` whitelist (exec_guard).

mod common;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use common::{root, tmp_path};
use prism::mcp_json::{self, arr, b, n, obj, s, Json};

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

fn prism_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn workdir(name: &str) -> PathBuf {
    let dir = tmp_path(&format!("v08_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sandbox")).unwrap();
    dir
}

fn spec(binary: &str, subcommands: &[&str], flags: &[&str], allow_positional: bool) -> Json {
    obj(vec![
        ("binary", s(binary)),
        (
            "subcommands",
            arr(subcommands.iter().map(|x| s(x)).collect()),
        ),
        ("flags", arr(flags.iter().map(|x| s(x)).collect())),
        ("allow_positional", b(allow_positional)),
        ("max_args", n(8)),
    ])
}

fn write_config(path: &Path, tools: Vec<(&str, Json)>, timeout_ms: i64, max_bytes: i64) {
    let cfg = obj(vec![
        ("timeout_ms", n(timeout_ms)),
        ("max_output_bytes", n(max_bytes)),
        ("require_os_sandbox", b(false)),
        ("tools", obj(tools)),
    ]);
    fs::write(path, mcp_json::to_string(&cfg)).unwrap();
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpClient {
    fn start(
        sandbox: &Path,
        config: Option<&Path>,
        envs: &[(&str, &str)],
        path_prefix: Option<&Path>,
    ) -> Self {
        let mut cmd = Command::new(mcp_bin());
        cmd.args(["--sandbox", sandbox.to_str().unwrap()]);
        if let Some(cfg) = config {
            cmd.args(["--tools-config", cfg.to_str().unwrap()]);
        }
        if let Some(prefix) = path_prefix {
            let old = env::var("PATH").unwrap_or_default();
            let sep = if cfg!(windows) { ";" } else { ":" };
            cmd.env("PATH", format!("{}{}{}", prefix.display(), sep, old));
        }
        for (key, value) in envs {
            cmd.env(key, value);
        }
        let mut child = cmd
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
        assert_eq!(
            init.get("result")
                .and_then(|r| r.get("serverInfo"))
                .and_then(|x| x.get("version"))
                .and_then(Json::as_str),
            Some("1.0.0")
        );
        client.notify("notifications/initialized");
        client
    }

    fn notify(&mut self, method: &str) {
        writeln!(
            self.stdin,
            "{}",
            mcp_json::to_string(&obj(vec![("jsonrpc", s("2.0")), ("method", s(method)),]))
        )
        .unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let msg = obj(vec![
            ("jsonrpc", s("2.0")),
            ("id", Json::Num(self.next_id.to_string())),
            ("method", s(method)),
            ("params", params),
        ]);
        writeln!(self.stdin, "{}", mcp_json::to_string(&msg)).unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert!(!line.trim().is_empty(), "empty MCP response");
        mcp_json::parse(line.trim()).expect("valid MCP JSON")
    }

    fn exec(&mut self, tool: &str, args: &[&str]) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![
                ("name", s("prism_exec_tool")),
                (
                    "arguments",
                    obj(vec![
                        ("tool", s(tool)),
                        ("args", arr(args.iter().map(|x| s(x)).collect())),
                    ]),
                ),
            ]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

fn result_text(result: &Json) -> String {
    result
        .get("content")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

fn error_code(result: &Json) -> String {
    result
        .get("structuredContent")
        .and_then(|sc| sc.get("errors"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|e| e.get("code"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

fn num_field(sc: &Json, key: &str) -> Option<i64> {
    match sc.get(key) {
        Some(Json::Num(raw)) => raw.parse::<i64>().ok(),
        _ => None,
    }
}

fn str_field<'a>(sc: &'a Json, key: &str) -> Option<&'a str> {
    sc.get(key).and_then(Json::as_str)
}

fn python_config() -> Option<(String, Option<PathBuf>)> {
    // Prefer py -3.12 on Windows; child processes run with env_clear() plus the
    // platform base whitelist (PATH/SYSTEMROOT/COMSPEC/TEMP/TMP on Windows).
    let candidates: [(&str, Vec<&str>); 4] = [
        ("py", vec!["-3.12"]),
        ("py", vec!["-3"]),
        ("python", vec![]),
        ("python3", vec![]),
    ];
    for (exe, args) in candidates {
        let ok = Command::new(exe)
            .args(&args)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            continue;
        }
        if exe == "python" || exe == "python3" {
            let clean = Command::new(exe)
                .args(&args)
                .args(["-c", "print('ok')"])
                .env_clear()
                .env("PATH", env::var("PATH").unwrap_or_default())
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if clean {
                return Some((exe.to_string(), None));
            }
            continue;
        }
        let out = Command::new(exe)
            .args(&args)
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .ok()?;
        if !out.status.success() {
            continue;
        }
        let exe_path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let parent = Path::new(&exe_path).parent().map(Path::to_path_buf);
        return Some(("python".to_string(), parent));
    }
    None
}

fn run_config_fail(sandbox: &Path, config: &Path) -> Output {
    Command::new(mcp_bin())
        .args([
            "--sandbox",
            sandbox.to_str().unwrap(),
            "--tools-config",
            config.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run prism-mcp with bad config")
}

#[test]
fn v08_exec_tool_is_denied_by_default() {
    let dir = workdir("default_deny");
    let sandbox = dir.join("sandbox");
    let mut c = McpClient::start(&sandbox, None, &[], None);
    let list = c.request("tools/list", obj(vec![]));
    let names: Vec<String> = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| t.get("name").and_then(Json::as_str).map(String::from))
        .collect();
    assert!(
        names.contains(&"prism_exec_tool".to_string()),
        "{:?}",
        names
    );
    let res = c.exec("git", &["status"]);
    assert_eq!(res.get("isError").and_then(Json::as_bool), Some(true));
    assert_eq!(error_code(&res), "E_TOOL_DENIED");
    assert!(result_text(&res).contains("prism-tools.json"));
    let sc = res.get("structuredContent").unwrap();
    assert!(str_field(sc, "hint").unwrap().contains("--tools-config"));
    c.finish();
}

#[test]
fn v08_dangerous_config_is_rejected_with_unsafe_code() {
    let dir = workdir("unsafe_configs");
    let sandbox = dir.join("sandbox");
    for bad in ["bash", "rm", "powershell", "curl", "cmd", "wget", "sh"] {
        let cfg_path = dir.join(format!("prism-tools-{}.json", bad));
        write_config(
            &cfg_path,
            vec![("danger", spec(bad, &[], &[], false))],
            15000,
            65536,
        );
        let out = run_config_fail(&sandbox, &cfg_path);
        assert_eq!(out.status.code(), Some(2), "bad={} out={:?}", bad, out);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("E_UNSAFE_TOOL_CONFIG"),
            "bad={} err={}",
            bad,
            err
        );
    }
}

#[test]
fn v08_config_inside_sandbox_and_protected_output_are_blocked() {
    let dir = workdir("protected_config");
    let sandbox = dir.join("sandbox");
    let inside_cfg = sandbox.join("prism-tools.json");
    write_config(
        &inside_cfg,
        vec![("git", spec("git", &["status"], &["--short"], false))],
        15000,
        65536,
    );
    let out = run_config_fail(&sandbox, &inside_cfg);
    assert_eq!(out.status.code(), Some(2), "{:?}", out);
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_PROTECTED_PATH"));

    let before = fs::read(&inside_cfg).unwrap();
    let src = root().join("examples").join("accuracy.prism");
    let out = Command::new(prism_bin())
        .args(["build", src.to_str().unwrap(), "-o", "prism-tools.json"])
        .current_dir(&sandbox)
        .output()
        .expect("run prism build");
    assert_eq!(out.status.code(), Some(2), "{:?}", out);
    assert!(String::from_utf8_lossy(&out.stdout).contains("E_PROTECTED_PATH"));
    assert_eq!(fs::read(&inside_cfg).unwrap(), before);
}

#[test]
fn v08_argument_injection_absolute_paths_and_bad_flags_are_denied() {
    let dir = workdir("arg_injection");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    write_config(
        &cfg,
        vec![
            (
                "git",
                spec(
                    "git",
                    &["status", "diff"],
                    &["--short", "--stat", "--no-color"],
                    false,
                ),
            ),
            ("unknown", spec("git", &["status"], &[], false)),
        ],
        15000,
        65536,
    );
    let mut c = McpClient::start(&sandbox, Some(&cfg), &[], None);
    let denied_cases: &[(&str, &[&str])] = &[
        ("git", &["status", ";", "echo"]),
        ("git", &["status", "&&", "echo"]),
        ("git", &["status", "||", "echo"]),
        ("git", &["status", "|", "more"]),
        ("git", &["status", "$(whoami)"]),
        ("git", &["status", "`id`"]),
        ("git", &["diff", "../secret"]),
        ("git", &["diff", "/etc/passwd"]),
        ("git", &["diff", "C:\\Windows\\System32"]),
        ("git", &["status", "--upload-pack=evil"]),
        ("git", &["push"]),
        ("git", &["status", "extra-positional"]),
    ];
    for (tool, args) in denied_cases {
        let res = c.exec(tool, args);
        assert_eq!(
            res.get("isError").and_then(Json::as_bool),
            Some(true),
            "tool={} args={:?}",
            tool,
            args
        );
        assert_eq!(
            error_code(&res),
            "E_TOOL_DENIED",
            "tool={} args={:?}",
            tool,
            args
        );
        assert!(!result_text(&res).is_empty());
    }
    let res = c.exec("bash", &["-c", "echo pwn"]);
    assert_eq!(error_code(&res), "E_TOOL_DENIED");
    c.finish();
}

#[test]
fn v08_allowed_tool_runs_with_clean_env_and_truncates_output() {
    let Some((python_name, prefix)) = python_config() else {
        panic!("python not available for v08 exec smoke test");
    };
    let dir = workdir("allowed_python");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    write_config(
        &cfg,
        vec![(
            "python",
            spec("python", &["-m unittest"], &["-q", "-v"], true),
        )],
        15000,
        128,
    );
    fs::write(
        sandbox.join("test_env_check.py"),
        r#"import os, unittest
class EnvCheck(unittest.TestCase):
    def test_clean_env(self):
        self.assertNotIn("HF_TOKEN", os.environ)
        self.assertNotIn("PRISM_TEST_SECRET", os.environ)
        self.assertNotIn("PYTHONPATH", os.environ)
        self.assertNotIn("CARGO_HOME", os.environ)
        self.assertNotIn("RUSTUP_HOME", os.environ)
        self.assertIn("PATH", os.environ)
        if os.name == "nt":
            self.assertIn("SYSTEMROOT", os.environ)
"#,
    )
    .unwrap();
    fs::write(
        sandbox.join("test_big_output.py"),
        r#"import unittest
print("X" * 4096)
class Big(unittest.TestCase):
    def test_ok(self):
        self.assertTrue(True)
"#,
    )
    .unwrap();
    assert_eq!(python_name, "python");
    let mut c = McpClient::start(
        &sandbox,
        Some(&cfg),
        &[
            ("HF_TOKEN", "NOT_A_REAL_SECRET_SENTINEL"),
            ("PRISM_TEST_SECRET", "LEAK_SENTINEL"),
            ("PYTHONPATH", "C:\\evil\\pythonpath"),
            ("CARGO_HOME", "safe-cargo-home"),
            ("RUSTUP_HOME", "safe-rustup-home"),
        ],
        prefix.as_deref(),
    );
    let res = c.exec("python", &["-m", "unittest", "-q", "test_env_check"]);
    assert_eq!(
        res.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        result_text(&res)
    );
    let sc = res.get("structuredContent").unwrap();
    assert_eq!(num_field(sc, "exit_code"), Some(0));
    assert_eq!(str_field(sc, "status"), Some("ok"));
    assert_eq!(sc.get("truncated").and_then(Json::as_bool), Some(false));
    let parsed = mcp_json::parse(&result_text(&res)).expect("structured text json");
    assert_eq!(str_field(&parsed, "status"), Some("ok"));

    // A spawned exec taints the session; a repeat exec is locked until the host resets it.
    let repeat = c.exec("python", &["-m", "unittest", "-q", "test_big_output"]);
    assert_eq!(error_code(&repeat), "E_SESSION_TAINT");
    c.finish();

    // Fresh session (untainted) for the bounded-output check.
    let mut c = McpClient::start(&sandbox, Some(&cfg), &[], prefix.as_deref());
    let big = c.exec("python", &["-m", "unittest", "-q", "test_big_output"]);
    assert_eq!(
        big.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        result_text(&big)
    );
    let big_sc = big.get("structuredContent").unwrap();
    assert_eq!(num_field(big_sc, "exit_code"), Some(0));
    assert_eq!(big_sc.get("truncated").and_then(Json::as_bool), Some(true));
    let stdout = str_field(big_sc, "stdout").unwrap();
    assert!(stdout.len() <= 128, "stdout len {}", stdout.len());
    assert!(stdout.starts_with("XXXX"));
    assert!(num_field(big_sc, "duration_ms").unwrap() >= 0);
    c.finish();
}

#[test]
fn v08_timeout_is_enforced() {
    let Some((python_name, prefix)) = python_config() else {
        panic!("python not available for v08 timeout test");
    };
    let dir = workdir("timeout");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    write_config(
        &cfg,
        vec![(
            python_name.as_str(),
            spec(&python_name, &["-m unittest"], &["-q"], true),
        )],
        200,
        65536,
    );
    fs::write(
        sandbox.join("test_sleep.py"),
        r#"import time, unittest
class Sleepy(unittest.TestCase):
    def test_sleep(self):
        time.sleep(5)
"#,
    )
    .unwrap();
    let mut c = McpClient::start(&sandbox, Some(&cfg), &[], prefix.as_deref());
    let res = c.exec("python", &["-m", "unittest", "-q", "test_sleep"]);
    assert_eq!(
        res.get("isError").and_then(Json::as_bool),
        Some(true),
        "{}",
        result_text(&res)
    );
    assert_eq!(error_code(&res), "E_TOOL_TIMEOUT");
    let sc = res.get("structuredContent").unwrap();
    assert_eq!(num_field(sc, "exit_code"), None);
    let duration = num_field(sc, "duration_ms").unwrap();
    assert!((150..3500).contains(&duration), "duration_ms={}", duration);
    assert_eq!(sc.get("status").and_then(Json::as_str), Some("error"));
    c.finish();
}

#[allow(dead_code)]
fn _unused(_: Output, _: &[&str]) {}
