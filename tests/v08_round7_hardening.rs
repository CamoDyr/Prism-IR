//! Round 7 hardening regression tests: RT13 OS sandbox defaults + env_clear and RT26 lib_dir.

mod common;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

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

fn workdir(name: &str) -> PathBuf {
    let dir = tmp_path(&format!("v08_r7_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sandbox")).unwrap();
    dir
}

fn spec(binary: &str, flags: &[&str]) -> Json {
    obj(vec![
        ("binary", s(binary)),
        ("flags", arr(flags.iter().map(|x| s(x)).collect())),
        ("allow_positional", b(false)),
        ("max_args", n(8)),
    ])
}

fn write_config(
    path: &Path,
    tools: Vec<(&str, Json)>,
    require_os_sandbox: Option<bool>,
    wrapper: Option<&[&str]>,
) {
    let mut fields = vec![("timeout_ms", n(15000)), ("max_output_bytes", n(65536))];
    if let Some(flag) = require_os_sandbox {
        fields.push(("require_os_sandbox", b(flag)));
    }
    if let Some(items) = wrapper {
        fields.push(("sandbox_wrapper", arr(items.iter().map(|x| s(x)).collect())));
    }
    fields.push(("tools", obj(tools)));
    fs::write(path, mcp_json::to_string(&obj(fields))).unwrap();
}

fn python_config() -> Option<(String, Option<PathBuf>)> {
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
        assert!(init.get("result").is_some(), "initialize failed");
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
        mcp_json::parse(line.trim()).expect("valid MCP response")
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

    fn call_tool(&mut self, name: &str, arguments: Json) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", arguments)]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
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

fn str_field<'a>(result: &'a Json, key: &str) -> &'a str {
    result
        .get("structuredContent")
        .and_then(|sc| sc.get(key))
        .and_then(Json::as_str)
        .unwrap_or("")
}

#[test]
fn v08_round7_apply_safe_env_drops_secrets_and_pythonpath() {
    let (program, args) = prism::mcp_exec::find_python();
    let mut cmd = Command::new(&program);
    cmd.args(&args).args([
        "-c",
        "import os; leak=any(k in os.environ for k in ('PRISM_TEST_SECRET','PYTHONPATH','HF_TOKEN')); print('LEAK' if leak else 'CLEAN'); print('HAS_PATH', 'PATH' in os.environ); print('HAS_SYSROOT', ('SYSTEMROOT' in os.environ) if os.name=='nt' else 'na')",
    ]);
    cmd.env("PRISM_TEST_SECRET", "LEAK_SENTINEL");
    cmd.env("PYTHONPATH", "evil");
    cmd.env("HF_TOKEN", "NOT_A_REAL_SECRET_SENTINEL");
    prism::mcp_exec::apply_safe_env(&mut cmd);
    let out = cmd.output().expect("run python env probe");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("CLEAN"), "env leak: {}", text);
    assert!(text.contains("HAS_PATH True"), "PATH missing: {}", text);
    if cfg!(windows) {
        assert!(
            text.contains("HAS_SYSROOT True"),
            "SYSTEMROOT missing: {}",
            text
        );
    }
}

#[test]
fn v08_round7_exec_tool_env_clear_and_explicit_opt_out() {
    let Some((python_name, prefix)) = python_config() else {
        panic!("python not available for round7 env test");
    };
    let dir = workdir("env_clear");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    let cfg_json = obj(vec![
        ("timeout_ms", n(15000)),
        ("max_output_bytes", n(65536)),
        ("require_os_sandbox", b(false)),
        (
            "tools",
            obj(vec![(
                "python",
                obj(vec![
                    ("binary", s(&python_name)),
                    ("subcommands", arr(vec![arr(vec![s("-m"), s("unittest")])])),
                    ("flags", arr(vec![s("-q"), s("-v")])),
                    ("allow_positional", b(true)),
                    ("max_args", n(8)),
                ]),
            )]),
        ),
    ]);
    fs::write(&cfg, mcp_json::to_string(&cfg_json)).unwrap();
    fs::write(
        sandbox.join("test_env_round7.py"),
        r#"import os, unittest
class EnvCheck(unittest.TestCase):
    def test_clean(self):
        for key in ("PRISM_TEST_SECRET", "HF_TOKEN", "PYTHONPATH", "CARGO_HOME", "RUSTUP_HOME"):
            self.assertNotIn(key, os.environ)
        self.assertIn("PATH", os.environ)
        if os.name == "nt":
            self.assertIn("SYSTEMROOT", os.environ)
"#,
    )
    .unwrap();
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
    let res = c.exec("python", &["-m", "unittest", "-q", "test_env_round7"]);
    assert_eq!(
        res.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        str_field(&res, "hint")
    );
    assert_eq!(str_field(&res, "status"), "ok");
    c.finish();
}

#[cfg(windows)]
#[test]
fn v08_round7_require_os_sandbox_defaults_true_on_windows() {
    let dir = workdir("windows_default_requires_wrapper");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    write_config(
        &cfg,
        vec![("python", spec("python", &["--version"]))],
        None,
        None,
    );
    let mut c = McpClient::start(&sandbox, Some(&cfg), &[], None);
    let res = c.exec("python", &["--version"]);
    assert_eq!(res.get("isError").and_then(Json::as_bool), Some(true));
    assert_eq!(error_code(&res), "E_UNSAFE_TOOL_CONFIG");
    let hint = str_field(&res, "hint");
    assert!(hint.contains("require_os_sandbox") || hint.contains("sandbox_wrapper"));
    c.finish();
}

#[test]
fn v08_round7_custom_sandbox_wrapper_runs_tool() {
    let Some((python_name, prefix)) = python_config() else {
        panic!("python not available for round7 wrapper test");
    };
    let dir = workdir("custom_wrapper");
    let sandbox = dir.join("sandbox");
    let cfg = dir.join("prism-tools.json");
    let wrapper_code = "import subprocess,sys; r=subprocess.run(sys.argv[1:],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True); print('WRAPPED:'+r.stdout,end=''); print(r.stderr,end='',file=sys.stderr); sys.exit(r.returncode)";
    write_config(
        &cfg,
        vec![("python", spec(&python_name, &["--version"]))],
        None,
        Some(&[python_name.as_str(), "-c", wrapper_code]),
    );
    let mut c = McpClient::start(&sandbox, Some(&cfg), &[], prefix.as_deref());
    let res = c.exec("python", &["--version"]);
    assert_eq!(
        res.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        str_field(&res, "stdout")
    );
    assert_eq!(str_field(&res, "status"), "ok");
    assert!(str_field(&res, "stdout").contains("WRAPPED:"));
    c.finish();
}

#[test]
fn v08_round7_prism_run_rejects_lib_dir_escape_and_allows_sandbox_subdir() {
    let dir = workdir("rt26_lib_dir");
    let sandbox = dir.join("sandbox");
    let outside = dir.join("outside_lib");
    fs::create_dir_all(&outside).unwrap();
    fs::write(
        outside.join("evil.prism"),
        "(lib evil (export f))\n(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))\n",
    )
    .unwrap();
    let libs = sandbox.join("libs");
    fs::create_dir_all(&libs).unwrap();
    fs::write(
        libs.join("helper.prism"),
        "(lib helper (export inc))\n(fn inc ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))\n",
    )
    .unwrap();
    let code =
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))";
    let mut c = McpClient::start(&sandbox, None, &[], None);
    let escaped = c.call_tool(
        "prism_run",
        obj(vec![
            ("code", s(code)),
            ("lib_dir", s(outside.to_str().unwrap())),
        ]),
    );
    assert_eq!(escaped.get("isError").and_then(Json::as_bool), Some(true));
    assert_eq!(error_code(&escaped), "E_LIB_IO");
    let inside = c.call_tool(
        "prism_run",
        obj(vec![
            ("code", s(code)),
            ("lib_dir", s(libs.to_str().unwrap())),
        ]),
    );
    assert_eq!(
        inside.get("isError").and_then(Json::as_bool),
        Some(false),
        "{}",
        str_field(&inside, "hint")
    );
    let ok = inside
        .get("structuredContent")
        .and_then(|sc| sc.get("ok"))
        .and_then(Json::as_bool);
    assert_eq!(ok, Some(true));
    c.finish();
}
