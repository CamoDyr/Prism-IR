//! v1.0 MCP regression tests for incremental multi-function module assembly.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::{root, tmp_path};
use prism::mcp_json::{self, obj, s, Json};

const FIRST_FN: &str = "(fn inc ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))";
const SECOND_FN: &str = "(fn twice ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 3)) (example (x 1) => 3) (call inc (call inc x)))";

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
    let dir = tmp_path(&format!("v10_multistep_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sandbox").join("stdlib")).unwrap();
    dir
}

fn str_field<'a>(j: &'a Json, key: &str) -> &'a str {
    j.get(key).and_then(Json::as_str).unwrap_or("")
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

fn first_error_code(result: &Json) -> String {
    result
        .get("structuredContent")
        .and_then(|sc| sc.get("errors"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .map(|e| str_field(e, "code").to_string())
        .unwrap_or_default()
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
        let info = init
            .get("result")
            .and_then(|r| r.get("serverInfo"))
            .expect("serverInfo");
        assert_eq!(str_field(info, "name"), "prism-mcp");
        assert_eq!(str_field(info, "version"), "1.0.0");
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

    fn call(&mut self, name: &str, args: Json) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", args)]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn shell_step(&mut self, step: &str) -> Json {
        let res = self.call("prism_shell_step", obj(vec![("step", s(step))]));
        res.get("structuredContent")
            .cloned()
            .expect("shell structuredContent")
    }

    fn run_file(&mut self, file: &str) -> Json {
        self.call("prism_run", obj(vec![("file", s(file))]))
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait prism-mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

fn assert_run_ok(result: &Json, functions: i64) {
    assert!(!bool_field(result, "isError"), "{:?}", result);
    let sc = result
        .get("structuredContent")
        .expect("run structuredContent");
    assert!(bool_field(sc, "ok"), "{:?}", sc);
    assert_eq!(str_field(sc, "status"), "ok");
    let explain = sc.get("explain").expect("explain");
    assert_eq!(num_field(explain, "functions"), Some(functions));
}

#[test]
fn v10_mcp_multistep_incremental_module_assembly() {
    let dir = workdir("assembly");
    let sb = dir.join("sandbox");
    let mut client = McpClient::start(&sb);

    // Step 1: write a module containing one function.
    let w = client.shell_step(&format!(
        "(step (write-file \"module.prism\" {:?}))",
        FIRST_FN
    ));
    assert_eq!(str_field(&w, "status"), "ok", "{:?}", w);
    assert!(!bool_field(&w, "tainted"));

    // Step 2: validate the partial single-function module via prism_run on the file.
    assert_run_ok(&client.run_file("module.prism"), 1);

    // Step 3: append a second function that calls the first; shell session persists.
    let appended = format!("\n{}", SECOND_FN);
    let a = client.shell_step(&format!(
        "(step (append-file \"module.prism\" {:?}))",
        appended
    ));
    assert_eq!(str_field(&a, "status"), "ok", "{:?}", a);
    assert!(!bool_field(&a, "tainted"));
    let st = client.shell_step("(step (status))");
    assert_eq!(str_field(&st, "status"), "ok");
    let status_text = str_field(&st, "output");
    assert!(status_text.contains("tainted=false"), "{}", status_text);
    assert!(status_text.contains("total_written="), "{}", status_text);

    // Step 4: validate the full multi-function module from the same file.
    assert_run_ok(&client.run_file("module.prism"), 2);
    let on_disk = fs::read_to_string(sb.join("module.prism")).unwrap();
    assert!(on_disk.contains("(fn inc "), "{}", on_disk);
    assert!(on_disk.contains("(fn twice "), "{}", on_disk);
    client.finish();

    // Overwrite path: step 3 may also replace the module via write-file.
    let mut client2 = McpClient::start(&sb);
    let full = format!("{}\n{}", FIRST_FN, SECOND_FN);
    let o = client2.shell_step(&format!("(step (write-file \"module.prism\" {:?}))", full));
    assert_eq!(str_field(&o, "status"), "ok", "{:?}", o);
    assert_run_ok(&client2.run_file("module.prism"), 2);
    client2.finish();
    let _ = dir;
}

#[test]
fn v10_mcp_prism_run_inline_multifunction_and_file_errors() {
    let dir = workdir("inline_errors");
    let sb = dir.join("sandbox");
    let mut client = McpClient::start(&sb);

    // Multi-function inline code still works (existing prism_run contract).
    let inline = format!("{}\n{}", FIRST_FN, SECOND_FN);
    let run = client.call("prism_run", obj(vec![("code", s(&inline))]));
    assert_run_ok(&run, 2);

    // file mode rejects traversal and non-.prism paths.
    let esc = client.run_file("../outside.prism");
    assert!(bool_field(&esc, "isError"), "{:?}", esc);
    assert_eq!(first_error_code(&esc), "E_SANDBOX");

    let txt = client.run_file("notes.txt");
    assert!(bool_field(&txt, "isError"), "{:?}", txt);
    assert_eq!(first_error_code(&txt), "E_SANDBOX");

    let missing = client.run_file("missing.prism");
    assert!(bool_field(&missing, "isError"), "{:?}", missing);
    assert_eq!(first_error_code(&missing), "E_IO");

    let both = client.call(
        "prism_run",
        obj(vec![("code", s(FIRST_FN)), ("file", s("module.prism"))]),
    );
    assert!(bool_field(&both, "isError"), "{:?}", both);
    assert_eq!(first_error_code(&both), "E_TOOL_ARGS");

    client.finish();
    let _ = dir;
}
