//! Integration tests for VibeMap: prism vibemap CLI, MCP instructions/hints and profiles.
mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::{prism, root, tmp_path};
use prism::mcp_json::{self, obj, s, Json};

const TAINT_CODE: &str = "(fn bad ((p str)) -> bool (cap fs_write) (pre (not (== p \"\"))) (post (== result true)) (example (p \"a\") => true) (write-file (read-file p) \"x\"))";
const STACK_CODE: &str = "(fn big ((b (bytes 66000))) -> u32 (cap none) (pre (> (bytes-len b) 0)) (post (<= result 66000)) (example (b b\"A\") => 1) (bytes-len b))";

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

fn sandbox(name: &str) -> PathBuf {
    let dir = tmp_path(&format!("v10_vibemap_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("stdlib")).unwrap();
    dir
}

fn jstr<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or("")
}

fn jnum<'a>(v: &'a Json, key: &str) -> Option<&'a str> {
    match v.get(key) {
        Some(Json::Num(raw)) => Some(raw.as_str()),
        _ => None,
    }
}

fn first_error_code(res: &Json) -> String {
    res.get("structuredContent")
        .and_then(|sc| sc.get("errors"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .map(|e| jstr(e, "code").to_string())
        .unwrap_or_default()
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    init: Json,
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
            init: Json::Null,
        };
        let init = client.request(
            "initialize",
            obj(vec![("protocolVersion", s("2025-06-18"))]),
        );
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
        client.init = init;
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

    fn call(&mut self, name: &str, args: Json) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", args)]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

#[test]
fn vibemap_cli_packet_firewall_human_and_json() {
    let (code, text) = prism(&["vibemap", "examples/packet_firewall.prism"]);
    assert_eq!(code, Some(0), "{}", text);
    for needle in [
        "VibeMap — Zero-Trust Module X-Ray",
        "Profile: sw-gb",
        "Capabilities: none=7 fs_read=0 fs_write=0",
        "Taint:        tainted_functions=0 params=0 returns=0 write_sinks=0",
        "Stack:        used 960 B / 65536 B",
        "Call depth: 3 / 64",
        "fn pkt_firewall_accept",
        "pre:  (>= (bytes-len hdr) 6)",
        "post: (<= result 1)",
        "Call graph (6 edges):",
        "main::pkt_firewall_accept -> main::pkt_classify",
    ] {
        assert!(text.contains(needle), "missing {:?} in:\n{}", needle, text);
    }
    let (code, text2) = prism(&["vibemap", "examples/packet_firewall.prism"]);
    assert_eq!(code, Some(0));
    assert_eq!(text, text2, "vibemap text must be deterministic");

    let (code, json_text) = prism(&["vibemap", "examples/packet_firewall.prism", "--json"]);
    assert_eq!(code, Some(0), "{}", json_text);
    let j = mcp_json::parse(json_text.trim()).expect("valid vibemap JSON");
    assert_eq!(jstr(&j, "profile"), "sw-gb");
    let summary = j.get("summary").unwrap();
    assert_eq!(jnum(summary, "stack_budget_bytes"), Some("65536"));
    assert_eq!(jnum(summary, "stack_used_bytes"), Some("960"));
    assert_eq!(jnum(summary, "max_call_depth"), Some("3"));
    assert_eq!(
        j.get("nodes").and_then(Json::as_arr).map(|a| a.len()),
        Some(7)
    );
    assert!(json_text.contains("\"signature\":\"pkt_firewall_accept (hdr:(bytes 20)) -> u32\""));
    assert!(json_text.contains("\"stack_bytes\":960"));
    let (code, bad) = prism(&[
        "vibemap",
        "examples/packet_firewall.prism",
        "--profile",
        "bogus",
    ]);
    assert_eq!(code, Some(2));
    assert!(bad.contains("E_USAGE"), "{}", bad);
}

#[test]
fn mcp_initialize_and_map_schema_document_vibemap() {
    let sb = sandbox("init");
    let mut c = McpClient::start(&sb);
    let instructions = c
        .init
        .get("result")
        .and_then(|r| r.get("instructions"))
        .and_then(Json::as_str)
        .unwrap_or("");
    for needle in [
        "prism_inspect_map",
        "VibeMap",
        "E_STACK_BUDGET",
        "E_TAINT_",
        "call graph",
    ] {
        assert!(
            instructions.contains(needle),
            "instructions missing {:?}: {}",
            needle,
            instructions
        );
    }
    let list = c.request("tools/list", obj(vec![]));
    let map_tool = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .find(|t| jstr(t, "name") == "prism_inspect_map")
        .expect("prism_inspect_map schema");
    let desc = jstr(map_tool, "description");
    for needle in ["VibeMap", "v10", "sw-gb", "taint", "stack", "call graph"] {
        assert!(
            desc.contains(needle),
            "map description missing {:?}: {}",
            needle,
            desc
        );
    }
    c.finish();
}

#[test]
fn mcp_vibemap_profiles_and_error_hints() {
    let sb = sandbox("map");
    let mut c = McpClient::start(&sb);
    let packet = fs::read_to_string(root().join("examples").join("packet_firewall.prism")).unwrap();
    let map = c.call(
        "prism_inspect_map",
        obj(vec![
            ("code", s(&packet)),
            ("profile", s("sw-gb")),
            ("format", s("json")),
        ]),
    );
    assert_eq!(
        map.get("isError").and_then(Json::as_bool),
        Some(false),
        "{:?}",
        map
    );
    let sc = map.get("structuredContent").unwrap();
    assert_eq!(jstr(sc, "profile"), "sw-gb");
    assert_eq!(
        jnum(sc.get("stack").unwrap(), "budget_bytes"),
        Some("65536")
    );
    assert_eq!(jnum(sc.get("stack").unwrap(), "used_bytes"), Some("960"));
    assert_eq!(
        jnum(sc.get("taint").unwrap(), "tainted_functions"),
        Some("0")
    );
    assert_eq!(
        sc.get("capabilities")
            .and_then(Json::as_arr)
            .map(|a| a.len()),
        Some(7)
    );
    assert_eq!(
        sc.get("edges").and_then(Json::as_arr).map(|a| a.len()),
        Some(6)
    );
    let text = map
        .get("content")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .map(|x| jstr(x, "text"))
        .unwrap_or("");
    assert!(text.contains("\"profile\": \"sw-gb\""), "{}", text);

    let v10_map = c.call(
        "prism_inspect_map",
        obj(vec![
            ("code", s("(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)")),
            ("profile", s("v10")),
        ]),
    );
    assert_eq!(v10_map.get("isError").and_then(Json::as_bool), Some(false));
    assert_eq!(
        jstr(v10_map.get("structuredContent").unwrap(), "profile"),
        "v10"
    );
    let bad_profile = c.call(
        "prism_inspect_map",
        obj(vec![
            ("code", s("(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)")),
            ("profile", s("bogus")),
        ]),
    );
    assert_eq!(first_error_code(&bad_profile), "E_PROFILE_TARGET");

    let bad_stack = c.call(
        "prism_run",
        obj(vec![
            ("code", s(STACK_CODE)),
            ("profile", s("sw-gb")),
            ("target", s("rust-nostd")),
        ]),
    );
    let stack_sc = bad_stack.get("structuredContent").unwrap();
    assert_eq!(jstr(stack_sc, "status"), "error");
    assert!(
        first_error_code(&bad_stack) == "E_STACK_BUDGET",
        "{:?}",
        bad_stack
    );
    assert!(
        jstr(stack_sc, "hint").contains("prism_inspect_map"),
        "{:?}",
        stack_sc
    );
    assert!(stack_sc.get("errors").is_some());

    let bad_taint = c.call(
        "prism_run",
        obj(vec![
            ("code", s(TAINT_CODE)),
            ("profile", s("v10")),
            ("target", s("rust")),
        ]),
    );
    let taint_sc = bad_taint.get("structuredContent").unwrap();
    assert_eq!(jstr(taint_sc, "status"), "error");
    assert!(
        first_error_code(&bad_taint).starts_with("E_TAINT_"),
        "{:?}",
        bad_taint
    );
    assert!(
        jstr(taint_sc, "hint").contains("prism_inspect_map"),
        "{:?}",
        taint_sc
    );

    let _ = c.call(
        "prism_shell_step",
        obj(vec![("step", s("(step (write-file \"a.txt\" \"hi\"))"))]),
    );
    let _ = c.call(
        "prism_shell_step",
        obj(vec![("step", s("(step (read-file \"a.txt\"))"))]),
    );
    let blocked = c.call(
        "prism_shell_step",
        obj(vec![("step", s("(step (write-file \"b.txt\" \"x\"))"))]),
    );
    let shell_sc = blocked.get("structuredContent").unwrap();
    assert_eq!(jstr(shell_sc, "status"), "error");
    assert_eq!(jstr(shell_sc, "code"), "E_SESSION_TAINT");
    assert!(
        jstr(shell_sc, "hint").contains("prism_inspect_map"),
        "{:?}",
        shell_sc
    );
    c.finish();
}
