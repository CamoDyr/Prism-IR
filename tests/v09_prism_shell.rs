//! v0.9 interactive/MCP `prism shell` regression tests.

mod common;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::{root, tmp_path};
use prism::mcp_json::{self, obj, s, Json};
use prism::shell_state::ShellSession;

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
    let dir = tmp_path(&format!("v09_shell_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sandbox").join("stdlib")).unwrap();
    dir
}

fn session(name: &str, strict_taint: bool) -> (PathBuf, ShellSession) {
    let dir = workdir(name);
    let sb = dir.join("sandbox");
    let canon = prism::sandbox_guard::validate_sandbox_dir(&sb).unwrap();
    let id = prism::sandbox_guard::capture_sandbox_identity(&canon).unwrap();
    let session = ShellSession::new(canon, id, strict_taint, "stdlib".to_string(), None);
    (sb, session)
}

fn step(session: &mut ShellSession, input: &str) -> Json {
    let text = session.step(input);
    mcp_json::parse(&text).expect("step returns valid JSON")
}

fn status_of(j: &Json) -> String {
    j.get("status")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

fn code_of(j: &Json) -> String {
    j.get("code")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

fn output_of(j: &Json) -> String {
    j.get("output")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

fn bool_field(j: &Json, key: &str) -> bool {
    j.get(key).and_then(Json::as_bool).unwrap_or(false)
}

fn num_field(j: &Json, key: &str) -> Option<i64> {
    match j.get(key) {
        Some(Json::Num(raw)) => raw.parse::<i64>().ok(),
        _ => None,
    }
}

fn run_shell_cli(sandbox: &Path, args: &[&str], input: &str) -> (i32, String) {
    let mut child = Command::new(prism_bin())
        .args(["--sandbox", sandbox.to_str().unwrap(), "shell"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn prism shell");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
    )
}

#[test]
fn v09_shell_repl_write_read_status() {
    let dir = workdir("repl");
    let sb = dir.join("sandbox");
    let input = "(step (write-file \"notes/a.txt\" \"hello shell\"))\n(step (read-file \"notes/a.txt\"))\n(step (status))\n";
    let (code, stdout) = run_shell_cli(&sb, &[], input);
    assert_eq!(code, 0, "stdout: {}", stdout);
    let lines: Vec<Json> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| mcp_json::parse(l).expect("valid CLI JSON"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(status_of(&lines[0]), "ok");
    assert_eq!(status_of(&lines[1]), "ok");
    assert_eq!(output_of(&lines[1]), "hello shell");
    assert!(bool_field(&lines[1], "tainted"));
    assert!(num_field(&lines[1], "fuel_left").unwrap() < 500_000);
    assert_eq!(status_of(&lines[2]), "ok");
    assert!(output_of(&lines[2]).contains("tainted=true"));
    assert!(output_of(&lines[2]).contains("fuel_left="));
    assert_eq!(
        fs::read_to_string(sb.join("notes/a.txt")).unwrap(),
        "hello shell"
    );
}

#[test]
fn v09_shell_session_taint_gate_and_reset() {
    let (sb, mut s) = session("taint", true);
    fs::write(sb.join("secret.txt"), "topsecret").unwrap();
    let r1 = step(&mut s, "(step (read-file \"secret.txt\"))");
    assert_eq!(status_of(&r1), "ok");
    assert_eq!(output_of(&r1), "topsecret");
    assert!(bool_field(&r1, "tainted"));
    let r2 = step(&mut s, "(step (write-file \"out.txt\" \"x\"))");
    assert_eq!(status_of(&r2), "error");
    assert_eq!(code_of(&r2), "E_SESSION_TAINT");
    assert!(!sb.join("out.txt").exists());
    let r3 = step(&mut s, "(step (exec \"git\" \"status\"))");
    assert_eq!(code_of(&r3), "E_SESSION_TAINT");
    let r4 = step(&mut s, "(step (reset-taint))");
    assert_eq!(status_of(&r4), "ok");
    assert!(!bool_field(&r4, "tainted"));
    let r5 = step(&mut s, "(step (write-file \"out.txt\" \"x\"))");
    assert_eq!(status_of(&r5), "ok");
    assert_eq!(fs::read_to_string(sb.join("out.txt")).unwrap(), "x");
}

#[test]
fn v09_shell_fuel_exhaustion_and_write_quota() {
    let (sb, mut s) = session("quota", true);
    fs::write(sb.join("data.txt"), "abc").unwrap();
    s.fuel_left = 50;
    let r = step(&mut s, "(step (read-file \"data.txt\"))");
    assert_eq!(status_of(&r), "error");
    assert_eq!(code_of(&r), "E_FUEL_EXHAUSTED");
    assert_eq!(num_field(&r, "fuel_left"), Some(50));
    s.fuel_left = 500_000;
    let big = "a".repeat(1_048_576);
    for i in 0..5 {
        let cmd = format!("(step (write-file \"blob{}.bin\" \"{}\"))", i, big);
        let r = step(&mut s, &cmd);
        assert_eq!(status_of(&r), "ok", "write {}: {:?}", i, r);
    }
    let sixth = format!("(step (write-file \"blob5.bin\" \"{}\"))", big);
    let r = step(&mut s, &sixth);
    assert_eq!(code_of(&r), "E_WRITE_QUOTA");
    assert!(!sb.join("blob5.bin").exists());
    let too_big = format!(
        "(step (write-file \"big.bin\" \"{}\"))",
        "b".repeat(1_048_577)
    );
    let r = step(&mut s, &too_big);
    assert_eq!(code_of(&r), "E_WRITE_QUOTA");
}

#[test]
fn v09_shell_protected_paths_and_sandbox_swap() {
    let (sb, mut s) = session("protect", true);
    for rel in ["Cargo.toml", ".env", "sub/.env"] {
        let r = step(&mut s, &format!("(step (write-file \"{}\" \"x\"))", rel));
        assert_eq!(code_of(&r), "E_PROTECTED_PATH", "{}", rel);
    }
    let r = step(&mut s, "(step (write-file \"../escape.txt\" \"x\"))");
    assert_eq!(code_of(&r), "E_SANDBOX");
    let r = step(&mut s, "(step (write-file \"notes/ok.txt\" \"ok\"))");
    assert_eq!(status_of(&r), "ok");
    let parent = sb.parent().unwrap().to_path_buf();
    let old = parent.join("old_sandbox");
    let outside = parent.join("outside");
    let _ = fs::remove_dir_all(&old);
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::rename(&sb, &old).unwrap();
    #[cfg(windows)]
    {
        let st = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                sb.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .current_dir(&parent)
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "mklink failed: {}",
            String::from_utf8_lossy(&st.stdout)
        );
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(&outside, &sb).unwrap();
    }
    let r = step(&mut s, "(step (status))");
    assert_eq!(status_of(&r), "error");
    assert_eq!(code_of(&r), "E_SANDBOX");
    #[cfg(windows)]
    {
        let _ = Command::new("cmd")
            .args(["/C", "rmdir", sb.to_str().unwrap()])
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = fs::remove_file(&sb);
    }
    let _ = fs::remove_dir_all(&outside);
    let _ = fs::remove_dir_all(&old);
}

#[test]
fn v09_shell_undo_session_rolls_back_three_changes() {
    let (sb, mut s) = session("undo", true);
    fs::create_dir_all(sb.join("notes")).unwrap();
    fs::write(sb.join("notes/keep.txt"), "v0").unwrap();
    let r = step(&mut s, "(step (write-file \"notes/keep.txt\" \"v1\"))");
    assert_eq!(status_of(&r), "ok");
    let r = step(&mut s, "(step (append-file \"notes/keep.txt\" \"+more\"))");
    assert_eq!(status_of(&r), "ok");
    let r = step(&mut s, "(step (write-file \"notes/new.txt\" \"fresh\"))");
    assert_eq!(status_of(&r), "ok");
    assert_eq!(
        fs::read_to_string(sb.join("notes/keep.txt")).unwrap(),
        "v1+more"
    );
    assert_eq!(
        fs::read_to_string(sb.join("notes/new.txt")).unwrap(),
        "fresh"
    );
    let r = step(&mut s, "(step (undo-session))");
    assert_eq!(status_of(&r), "ok");
    assert!(output_of(&r).contains("restored=1"));
    assert!(output_of(&r).contains("removed=1"));
    assert_eq!(fs::read_to_string(sb.join("notes/keep.txt")).unwrap(), "v0");
    assert!(!sb.join("notes/new.txt").exists());
    let r = step(&mut s, "(step (undo-session))");
    assert_eq!(status_of(&r), "ok");
    assert!(output_of(&r).contains("restored=0 removed=0"));
}

#[test]
fn v09_shell_run_ir_step_executes_module() {
    let (_sb, mut s) = session("runir", true);
    let code = r#"(fn inc ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))"#;
    let cmd = format!("(step (run-ir {:?}))", code);
    let r = step(&mut s, &cmd);
    assert_eq!(status_of(&r), "ok", "{:?}", r);
    assert!(bool_field(&r, "tainted"));
    let bad = step(&mut s, "(step (run-ir \"(fn broken\"))");
    assert_eq!(status_of(&bad), "error");
}

#[test]
fn v09_shell_emit_gbnf_valid() {
    let out = Command::new(prism_bin())
        .args(["shell", "--emit-gbnf"])
        .output()
        .expect("run prism shell --emit-gbnf");
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n");
    assert_eq!(text, prism::shell_gbnf::grammar().replace("\r\n", "\n"));
    for token in [
        "root",
        "step",
        "read-file",
        "write-file",
        "append-file",
        "exec",
        "run-ir",
        "status",
        "reset-taint",
        "undo-session",
    ] {
        assert!(text.contains(token), "missing {}", token);
    }
    let docs = include_str!("../docs/prism_shell.gbnf").replace("\r\n", "\n");
    assert_eq!(text, docs);
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpClient {
    fn start(sandbox: &Path, extra_args: &[&str]) -> Self {
        let mut child = Command::new(mcp_bin())
            .args(["--sandbox", sandbox.to_str().unwrap()])
            .args(extra_args)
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
        assert!(init.get("result").is_some());
        writeln!(
            client.stdin,
            "{}",
            mcp_json::to_string(&obj(vec![
                ("jsonrpc", s("2.0")),
                ("method", s("notifications/initialized")),
            ]))
        )
        .unwrap();
        client.stdin.flush().unwrap();
        client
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

    fn shell_step(&mut self, step_text: &str) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![
                ("name", s("prism_shell_step")),
                ("arguments", obj(vec![("step", s(step_text))])),
            ]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait prism-mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

#[test]
fn v09_shell_mcp_prism_shell_step_persistent() {
    let dir = workdir("mcp");
    let sb = dir.join("sandbox");
    let mut client = McpClient::start(&sb, &["--allow-model-reset-taint"]);
    let list = client.request("tools/list", obj(vec![]));
    let names: Vec<String> = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .filter_map(|t| t.get("name").and_then(Json::as_str).map(String::from))
        .collect();
    assert!(
        names.contains(&"prism_shell_step".to_string()),
        "{:?}",
        names
    );
    let r1 = client.shell_step("(step (write-file \"mcp/a.txt\" \"hi\"))");
    let sc1 = r1.get("structuredContent").unwrap();
    assert_eq!(status_of(sc1), "ok");
    let r2 = client.shell_step("(step (read-file \"mcp/a.txt\"))");
    let sc2 = r2.get("structuredContent").unwrap();
    assert_eq!(status_of(sc2), "ok");
    assert_eq!(output_of(sc2), "hi");
    let r3 = client.shell_step("(step (write-file \"mcp/b.txt\" \"no\"))");
    let sc3 = r3.get("structuredContent").unwrap();
    assert_eq!(code_of(sc3), "E_SESSION_TAINT");
    let r4 = client.shell_step("(step (reset-taint))");
    assert_eq!(status_of(r4.get("structuredContent").unwrap()), "ok");
    let r5 = client.shell_step("(step (write-file \"mcp/b.txt\" \"yes\"))");
    assert_eq!(status_of(r5.get("structuredContent").unwrap()), "ok");
    assert_eq!(fs::read_to_string(sb.join("mcp/a.txt")).unwrap(), "hi");
    assert_eq!(fs::read_to_string(sb.join("mcp/b.txt")).unwrap(), "yes");
    client.finish();
}

#[test]
fn v09_shell_nonstrict_taint_and_exec_disabled() {
    let dir = workdir("nonstrict");
    let sb = dir.join("sandbox");
    let mut s = ShellSession::open(&sb, false, "stdlib".to_string(), None).unwrap();
    fs::write(sb.join("secret.txt"), "s").unwrap();
    let r = step(&mut s, "(step (read-file \"secret.txt\"))");
    assert!(bool_field(&r, "tainted"));
    let r = step(&mut s, "(step (write-file \"out.txt\" \"ok\"))");
    assert_eq!(status_of(&r), "ok");
    assert_eq!(fs::read_to_string(sb.join("out.txt")).unwrap(), "ok");
    let r = step(&mut s, "(step (exec \"git\" \"status\"))");
    assert_eq!(code_of(&r), "E_TOOL_DENIED");
    let r = step(&mut s, "(step (bogus))");
    assert_eq!(code_of(&r), "E_STEP_SYNTAX");
    let r = step(&mut s, "(step (status)");
    assert_eq!(code_of(&r), "E_STEP_SYNTAX");
}

#[test]
fn v09_shell_round8_protected_alias_and_hardlink() {
    let dir = workdir("r8_alias");
    let sb = dir.join("sandbox");
    let cargo = sb.join("Cargo.toml");
    fs::write(&cargo, "ORIGINAL_CARGO\n").unwrap();
    let canon = prism::sandbox_guard::validate_sandbox_dir(&sb).unwrap();
    let id = prism::sandbox_guard::capture_sandbox_identity(&canon).unwrap();
    let mut s = ShellSession::new(canon, id, true, "stdlib".to_string(), None);
    for rel in [
        "Cargo.toml.",
        "Cargo.toml ",
        "Cargo.toml::$DATA",
        "CON",
        "NUL",
    ] {
        for cmd in ["write-file", "append-file"] {
            let r = step(&mut s, &format!("(step ({} \"{}\" \"PWN\"))", cmd, rel));
            assert_eq!(status_of(&r), "error", "{} {}", cmd, rel);
            assert!(
                matches!(code_of(&r).as_str(), "E_PROTECTED_PATH" | "E_SANDBOX"),
                "{} {} -> {:?}",
                cmd,
                rel,
                r
            );
        }
    }
    assert_eq!(fs::read_to_string(&cargo).unwrap(), "ORIGINAL_CARGO\n");
    let r = step(
        &mut s,
        "(step (write-file \".prism_backup/run-00000001/meta.txt\" \"x\"))",
    );
    assert_eq!(code_of(&r), "E_PROTECTED_PATH");
    let outside = dir.join("outside_target.txt");
    fs::write(&outside, "OUTSIDE_ORIGINAL").unwrap();
    let link = sb.join("hlink.txt");
    fs::hard_link(&outside, &link).unwrap();
    for cmd in ["write-file", "append-file"] {
        let r = step(&mut s, &format!("(step ({} \"hlink.txt\" \"PWN\"))", cmd));
        assert_eq!(code_of(&r), "E_SANDBOX", "{} hardlink: {:?}", cmd, r);
    }
    let r = step(&mut s, "(step (read-file \"hlink.txt\"))");
    assert_eq!(code_of(&r), "E_SANDBOX");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "OUTSIDE_ORIGINAL");
    assert_eq!(fs::read_to_string(&link).unwrap(), "OUTSIDE_ORIGINAL");
    #[cfg(windows)]
    {
        let alias = sb.join("CARGO~1.TOM");
        let active = fs::canonicalize(&alias).ok().and_then(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
        }) == Some("cargo.toml".to_string());
        if active {
            for cmd in ["write-file", "append-file"] {
                let r = step(&mut s, &format!("(step ({} \"CARGO~1.TOM\" \"PWN\"))", cmd));
                assert_eq!(status_of(&r), "error", "8.3 alias {}: {:?}", cmd, r);
                assert!(
                    matches!(code_of(&r).as_str(), "E_PROTECTED_PATH" | "E_SANDBOX"),
                    "{:?}",
                    r
                );
            }
            assert_eq!(fs::read_to_string(&cargo).unwrap(), "ORIGINAL_CARGO\n");
        }
    }
}

#[test]
fn v09_shell_round8_undo_readonly_preflight_is_atomic() {
    let (sb, mut s) = session("r8_undo", true);
    for i in 0..5 {
        fs::write(sb.join(format!("orig{}.txt", i)), format!("orig{}", i)).unwrap();
    }
    for i in 0..5 {
        let r = step(
            &mut s,
            &format!("(step (write-file \"orig{}.txt\" \"mod{}\"))", i, i),
        );
        assert_eq!(status_of(&r), "ok");
    }
    for i in 0..5 {
        let r = step(
            &mut s,
            &format!("(step (append-file \"orig{}.txt\" \"+app\"))", i),
        );
        assert_eq!(status_of(&r), "ok");
    }
    for i in 0..5 {
        let r = step(
            &mut s,
            &format!("(step (write-file \"new{}.txt\" \"new{}\"))", i, i),
        );
        assert_eq!(status_of(&r), "ok");
    }
    let ro = sb.join("orig2.txt");
    let original_perms = fs::metadata(&ro).unwrap().permissions();
    let mut perms = original_perms.clone();
    perms.set_readonly(true);
    fs::set_permissions(&ro, perms).unwrap();
    let r = step(&mut s, "(step (undo-session))");
    assert_eq!(status_of(&r), "error");
    assert_eq!(code_of(&r), "E_UNDO");
    for i in 0..5 {
        assert_eq!(
            fs::read_to_string(sb.join(format!("orig{}.txt", i))).unwrap(),
            format!("mod{}+app", i)
        );
        assert_eq!(
            fs::read_to_string(sb.join(format!("new{}.txt", i))).unwrap(),
            format!("new{}", i)
        );
    }
    fs::set_permissions(&ro, original_perms).unwrap();
    let r = step(&mut s, "(step (undo-session))");
    assert_eq!(status_of(&r), "ok", "{:?}", r);
    assert!(output_of(&r).contains("restored=5"));
    assert!(output_of(&r).contains("removed=5"));
    for i in 0..5 {
        assert_eq!(
            fs::read_to_string(sb.join(format!("orig{}.txt", i))).unwrap(),
            format!("orig{}", i)
        );
        assert!(!sb.join(format!("new{}.txt", i)).exists());
    }
    let r = step(&mut s, "(step (undo-session))");
    assert!(output_of(&r).contains("restored=0 removed=0"));
}

#[test]
fn v09_shell_round9_repeated_overwrites_and_append_undo() {
    let (sb, mut s) = session("r9_overwrite", true);
    fs::create_dir_all(sb.join("notes")).unwrap();
    fs::write(sb.join("notes/keep.txt"), "original").unwrap();
    for v in ["v1", "v2", "v3", "v4", "v5"] {
        let r = step(
            &mut s,
            &format!("(step (write-file \"notes/keep.txt\" \"{}\"))", v),
        );
        assert_eq!(status_of(&r), "ok", "{:?}", r);
    }
    let r = step(&mut s, "(step (append-file \"notes/keep.txt\" \"+tail\"))");
    assert_eq!(status_of(&r), "ok");
    for v in ["c1", "c2", "c3"] {
        let r = step(
            &mut s,
            &format!("(step (write-file \"notes/created.txt\" \"{}\"))", v),
        );
        assert_eq!(status_of(&r), "ok");
    }
    assert_eq!(
        fs::read_to_string(sb.join("notes/keep.txt")).unwrap(),
        "v5+tail"
    );
    let r = step(&mut s, "(step (undo-session))");
    assert_eq!(status_of(&r), "ok", "{:?}", r);
    assert!(output_of(&r).contains("restored=1"));
    assert!(output_of(&r).contains("removed=1"));
    assert_eq!(
        fs::read_to_string(sb.join("notes/keep.txt")).unwrap(),
        "original"
    );
    assert!(!sb.join("notes/created.txt").exists());
    let r = step(&mut s, "(step (undo-session))");
    assert!(output_of(&r).contains("restored=0 removed=0"));
}

#[cfg(windows)]
fn short_alias(dir: &Path, long: &str) -> Option<String> {
    let out = Command::new("cmd")
        .args(["/C", "dir", "/X", dir.to_str()?])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line
            .to_ascii_lowercase()
            .contains(&long.to_ascii_lowercase())
        {
            for tok in line.split_whitespace() {
                if tok.contains('~') {
                    return Some(tok.to_string());
                }
            }
        }
    }
    None
}

#[test]
fn v09_shell_round9_alias_and_case_snapshot_consistency() {
    let (sb, mut s) = session("r9_alias", true);
    fs::create_dir_all(sb.join(".prism_backup").join("run-00000001")).unwrap();
    fs::write(
        sb.join(".prism_backup")
            .join("run-00000001")
            .join("meta.txt"),
        "META_ORIGINAL",
    )
    .unwrap();
    fs::create_dir_all(sb.join("notes")).unwrap();
    fs::write(sb.join("notes/keep.txt"), "ORIGINAL").unwrap();

    #[cfg(windows)]
    {
        let r = step(&mut s, "(step (write-file \"NOTES/KEEP.TXT\" \"upper\"))");
        assert_eq!(status_of(&r), "ok");
        let r = step(&mut s, "(step (write-file \"notes/keep.txt\" \"lower\"))");
        assert_eq!(status_of(&r), "ok");
        let r = step(&mut s, "(step (undo-session))");
        assert_eq!(status_of(&r), "ok", "{:?}", r);
        assert_eq!(
            fs::read_to_string(sb.join("notes/keep.txt")).unwrap(),
            "ORIGINAL"
        );

        if let Some(alias) = short_alias(&sb, ".prism_backup") {
            for rel in [
                format!("{}/new.txt", alias),
                format!("{}/nested/new.txt", alias),
            ] {
                for cmd in ["write-file", "append-file"] {
                    let r = step(&mut s, &format!("(step ({} \"{}\" \"PWN\"))", cmd, rel));
                    assert_eq!(code_of(&r), "E_PROTECTED_PATH", "{} {}: {:?}", cmd, rel, r);
                }
            }
            assert!(!sb.join(".prism_backup/new.txt").exists());
            assert!(!sb.join(".prism_backup/nested").exists());
        }

        let long = "longfilename_r9.txt";
        fs::write(sb.join("notes").join(long), "LONG_ORIGINAL").unwrap();
        if let Some(alias) = short_alias(&sb.join("notes"), long) {
            let r = step(
                &mut s,
                &format!("(step (write-file \"notes/{}\" \"via-alias\"))", alias),
            );
            assert_eq!(status_of(&r), "ok");
            let r = step(
                &mut s,
                &format!("(step (write-file \"notes/{}\" \"via-long\"))", long),
            );
            assert_eq!(status_of(&r), "ok");
            let r = step(&mut s, "(step (undo-session))");
            assert_eq!(status_of(&r), "ok", "{:?}", r);
            assert_eq!(
                fs::read_to_string(sb.join("notes").join(long)).unwrap(),
                "LONG_ORIGINAL"
            );
        }

        let uni = "notes/café.txt";
        fs::write(sb.join(uni), "UNI_ORIGINAL").unwrap();
        let r = step(&mut s, "(step (write-file \"NOTES/CAFÉ.TXT\" \"upper\"))");
        assert_eq!(status_of(&r), "ok");
        let r = step(&mut s, "(step (write-file \"notes/café.txt\" \"lower\"))");
        assert_eq!(status_of(&r), "ok");
        let r = step(&mut s, "(step (undo-session))");
        assert_eq!(status_of(&r), "ok", "{:?}", r);
        assert_eq!(fs::read_to_string(sb.join(uni)).unwrap(), "UNI_ORIGINAL");
    }
    #[cfg(not(windows))]
    {
        let r = step(&mut s, "(step (status))");
        assert_eq!(status_of(&r), "ok");
    }
}

#[test]
fn v09_shell_round8_invalid_utf8_and_grammar_controls() {
    let dir = workdir("r8_utf8");
    let sb = dir.join("sandbox");
    let mut child = Command::new(prism_bin())
        .args(["--sandbox", sb.to_str().unwrap(), "shell"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn prism shell");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"\xff\xfe\n(step (status))\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let lines: Vec<Json> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| mcp_json::parse(l).expect("valid JSON"))
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(code_of(&lines[0]), "E_STEP_SYNTAX");
    assert_eq!(status_of(&lines[1]), "ok");
    let g = prism::shell_gbnf::grammar();
    assert!(g.contains("\\x00-\\x1f"));
    let (_sb2, mut s) = session("r8_ctrl", true);
    let raw_ctrl = format!("(step (write-file \"a{}\" \"x\"))", '\u{1}');
    assert_eq!(code_of(&step(&mut s, &raw_ctrl)), "E_STEP_SYNTAX");
    assert_eq!(
        code_of(&step(&mut s, "(step\u{00a0}(status))")),
        "E_STEP_SYNTAX"
    );
}

#[test]
fn v09_shell_mcp_reset_taint_denied_by_default() {
    let dir = workdir("mcp_deny_reset");
    let sb = dir.join("sandbox");
    fs::write(sb.join("secret.txt"), "TOPSECRET").unwrap();
    let mut client = McpClient::start(&sb, &[]);
    let r1 = client.shell_step("(step (read-file \"secret.txt\"))");
    let sc1 = r1.get("structuredContent").unwrap();
    assert_eq!(status_of(sc1), "ok");
    assert!(bool_field(sc1, "tainted"));
    let r2 = client.shell_step("(step (reset-taint))");
    let sc2 = r2.get("structuredContent").unwrap();
    assert_eq!(status_of(sc2), "error");
    assert_eq!(code_of(sc2), "E_TAINT_RESET_DENIED");
    assert!(bool_field(sc2, "tainted"));
    assert!(r2.get("isError").and_then(Json::as_bool).unwrap_or(false));
    let r3 = client.shell_step("(step (write-file \"out.txt\" \"x\"))");
    let sc3 = r3.get("structuredContent").unwrap();
    assert_eq!(code_of(sc3), "E_SESSION_TAINT");
    assert!(!sb.join("out.txt").exists());
    client.finish();
}

#[test]
fn v09_shell_mcp_allow_model_reset_taint_and_untrusted_gbnf() {
    let dir = workdir("mcp_allow_reset");
    let sb = dir.join("sandbox");
    fs::write(sb.join("secret.txt"), "TOPSECRET").unwrap();
    let mut client = McpClient::start(&sb, &["--allow-model-reset-taint"]);
    let r1 = client.shell_step("(step (read-file \"secret.txt\"))");
    assert!(bool_field(r1.get("structuredContent").unwrap(), "tainted"));
    let r2 = client.shell_step("(step (reset-taint))");
    let sc2 = r2.get("structuredContent").unwrap();
    assert_eq!(status_of(sc2), "ok");
    assert!(!bool_field(sc2, "tainted"));
    let r3 = client.shell_step("(step (write-file \"out.txt\" \"x\"))");
    assert_eq!(status_of(r3.get("structuredContent").unwrap()), "ok");
    client.finish();
    let out = Command::new(prism_bin())
        .args(["shell", "--emit-gbnf", "--no-reset-taint"])
        .output()
        .expect("run prism shell --emit-gbnf --no-reset-taint");
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n");
    assert_eq!(
        text,
        prism::shell_gbnf::grammar_no_reset_taint().replace("\r\n", "\n")
    );
    assert!(!text.contains("reset-taint"));
    for token in [
        "read-file",
        "write-file",
        "append-file",
        "exec",
        "run-ir",
        "status",
        "undo-session",
    ] {
        assert!(text.contains(token), "missing {}", token);
    }
    let docs = include_str!("../docs/prism_shell_untrusted.gbnf").replace("\r\n", "\n");
    assert_eq!(text, docs);
}
