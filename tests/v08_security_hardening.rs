//! Security-hardening regression tests for Prism-IR v0.8 (Round 4).
//!
//! Covers protected-output aliases (RT01/02/05), MCP sandbox startup and swap
//! guards (RT04/06), undo containment (RT15-17), GBNF/loop contract (RT19/20)
//! and exec/runtime argument hazards (S7).

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use common::{root, tmp_path};
use prism::exec_guard::{validate_args, ToolSpec};
use prism::mcp_json::{self, arr, b, n, obj, s, Json};

const HELLO: &str =
    "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))\n";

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
    let dir = tmp_path(&format!("v08_sec_{}", name));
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

fn cmd_ok(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("cmd")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run cmd");
    assert!(
        out.status.success(),
        "cmd {:?} failed: {}{}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn hex_path(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}

fn forged_run(proj: &Path, run_name: &str, meta: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let run = proj.join(".prism_backup").join(run_name);
    fs::create_dir_all(&run).unwrap();
    for (name, bytes) in files {
        fs::write(run.join(name), bytes).unwrap();
    }
    fs::write(run.join("meta.txt"), meta).unwrap();
    run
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

fn write_config(path: &Path, tools: Vec<(&str, Json)>) {
    let cfg = obj(vec![
        ("timeout_ms", n(15000)),
        ("max_output_bytes", n(65536)),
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
    fn start(sandbox: &Path, config: Option<&Path>) -> Self {
        let mut cmd = Command::new(mcp_bin());
        cmd.args(["--sandbox", sandbox.to_str().unwrap()]);
        if let Some(cfg) = config {
            cmd.args(["--tools-config", cfg.to_str().unwrap()]);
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
        assert!(
            init.get("result").is_some(),
            "initialize failed: {}",
            mcp_json::to_string(&init)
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

    fn call_tool(&mut self, name: &str, arguments: Json) -> Json {
        let resp = self.request(
            "tools/call",
            obj(vec![("name", s(name)), ("arguments", arguments)]),
        );
        resp.get("result").cloned().expect("tool result")
    }

    fn exec(&mut self, tool: &str, args: &[&str]) -> Json {
        self.call_tool(
            "prism_exec_tool",
            obj(vec![
                ("tool", s(tool)),
                ("args", arr(args.iter().map(|x| s(x)).collect())),
            ]),
        )
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait mcp");
        assert!(status.success(), "prism-mcp exit: {:?}", status);
    }
}

fn is_error(result: &Json) -> bool {
    result
        .get("isError")
        .and_then(Json::as_bool)
        .unwrap_or(false)
}

fn first_error_code(result: &Json) -> String {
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

fn assert_protected_refusal(dir: &Path, args: &[&str], protected: &str, sentinel: &str) {
    let out = run_prism(dir, args);
    let text = combined(&out);
    assert_eq!(
        out.status.code(),
        Some(2),
        "args {:?} should be rejected: {}",
        args,
        text
    );
    assert!(
        text.contains("E_PROTECTED_PATH"),
        "args {:?} missing E_PROTECTED_PATH: {}",
        args,
        text
    );
    assert_eq!(
        fs::read_to_string(dir.join(protected)).unwrap(),
        sentinel,
        "protected '{}' must stay unchanged",
        protected
    );
}

#[test]
fn v08_protected_output_trailing_dot_and_space_are_rejected() {
    let base = workdir("rt01_trailing");
    let cases = [
        ("cargo_trailing_dot", "Cargo.toml", "Cargo.toml."),
        ("cargo_trailing_space", "Cargo.toml", "Cargo.toml "),
        (
            "tools_trailing_dot",
            "prism-tools.json",
            "prism-tools.json.",
        ),
        (
            "tools_trailing_space",
            "prism-tools.json",
            "prism-tools.json ",
        ),
        ("pem_trailing_dot", "secret.pem", "secret.pem."),
        ("control_direct_cargo", "Cargo.toml", "Cargo.toml"),
    ];
    for (label, protected, out_arg) in cases {
        let dir = base.join(label);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("hello.prism"), HELLO).unwrap();
        let sentinel = format!("SENTINEL-{}\n", label);
        fs::write(dir.join(protected), &sentinel).unwrap();
        assert_protected_refusal(
            &dir,
            &["build", "hello.prism", "-o", out_arg],
            protected,
            &sentinel,
        );
        assert!(
            !dir.join(".prism_backup").exists(),
            "{}: rejected output must not create a snapshot",
            label
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_protected_output_ads_and_short_name_aliases_are_rejected() {
    let base = workdir("rt02_aliases");
    for (label, protected, out_arg) in [
        ("ads_cargo", "Cargo.toml", "Cargo.toml::$DATA"),
        ("ads_tools", "prism-tools.json", "prism-tools.json::$DATA"),
        ("ads_pem", "secret.pem", "secret.pem::$DATA"),
    ] {
        let dir = base.join(label);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("hello.prism"), HELLO).unwrap();
        let sentinel = format!("SENTINEL-{}\n", label);
        fs::write(dir.join(protected), &sentinel).unwrap();
        assert_protected_refusal(
            &dir,
            &["build", "hello.prism", "-o", out_arg],
            protected,
            &sentinel,
        );
    }

    let dir = base.join("shortname_cargo");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("hello.prism"), HELLO).unwrap();
    fs::write(dir.join("Cargo.toml"), "SENTINEL-SHORT\n").unwrap();
    let short_full = cmd_ok(&dir, &["/c", "for %I in (Cargo.toml) do @echo %~sI"]);
    let short_name = Path::new(short_full.trim())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let short_alias = !short_name.is_empty()
        && !short_name.eq_ignore_ascii_case("Cargo.toml")
        && dir.join(&short_name).exists();
    if short_alias {
        assert_protected_refusal(
            &dir,
            &["build", "hello.prism", "-o", &short_name],
            "Cargo.toml",
            "SENTINEL-SHORT\n",
        );
    }

    for spelling in ["cargo.toml", "sub/../Cargo.toml"] {
        assert_protected_refusal(
            &dir,
            &["build", "hello.prism", "-o", spelling],
            "Cargo.toml",
            "SENTINEL-SHORT\n",
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_mcp_rejects_unc_and_device_sandbox_paths() {
    let bad_paths = [
        r"\\localhost\C$\Windows",
        r"\\localhost\C$\",
        r"\\.\C:\Windows",
        r"\\?\UNC\localhost\C$\Windows",
        r"\\?\C:\Windows",
        "//localhost/C$/Windows",
    ];
    for bad in bad_paths {
        let out = Command::new(mcp_bin())
            .args(["--sandbox", bad])
            .stdin(Stdio::null())
            .output()
            .expect("run prism-mcp");
        assert_eq!(
            out.status.code(),
            Some(2),
            "sandbox {:?} must be rejected, stderr: {}",
            bad,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("E_SANDBOX"),
            "sandbox {:?} stderr missing E_SANDBOX: {}",
            bad,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[cfg(windows)]
#[test]
fn v08_protected_hardlink_and_junction_outputs_are_rejected() {
    let base = workdir("rt05_links");

    let d1 = base.join("hardlink_same_project");
    fs::create_dir_all(&d1).unwrap();
    fs::write(d1.join("hello.prism"), HELLO).unwrap();
    fs::write(d1.join("Cargo.toml"), "SENTINEL-CARGO\n").unwrap();
    cmd_ok(&d1, &["/c", "mklink", "/H", "alias.rs", "Cargo.toml"]);
    assert_protected_refusal(
        &d1,
        &["build", "hello.prism", "-o", "alias.rs"],
        "Cargo.toml",
        "SENTINEL-CARGO\n",
    );
    assert_protected_refusal(
        &d1,
        &["build", "hello.prism", "-o", "alias.rs", "--force"],
        "Cargo.toml",
        "SENTINEL-CARGO\n",
    );

    let d3 = base.join("junction_outdir");
    fs::create_dir_all(&d3).unwrap();
    fs::write(d3.join("hello.prism"), HELLO).unwrap();
    let outside3 = base.join("outside_junction_dir");
    fs::create_dir_all(&outside3).unwrap();
    cmd_ok(
        &d3,
        &["/c", "mklink", "/J", "outdir", "outside_junction_dir"],
    );
    for args in [
        vec!["build", "hello.prism", "-o", "outdir/out.rs"],
        vec!["build", "hello.prism", "-o", "outdir/out.rs", "--force"],
    ] {
        let out = run_prism(&d3, &args);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(2), "{}", text);
        assert!(text.contains("E_PROTECTED_PATH"), "{}", text);
        assert!(!outside3.join("out.rs").exists());
        assert!(!outside3.join("out.rs.manifest.json").exists());
    }

    let junction = d3.join("outdir");
    cmd_ok(&base, &["/c", "rmdir", junction.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&base);
}

#[cfg(windows)]
#[test]
fn v08_mcp_sandbox_swap_rejected_on_all_tools() {
    let base = workdir("rt06_swap");
    let sandbox = base.join("sandboxA");
    let outside = base.join("outside");
    fs::create_dir_all(&sandbox).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("outside_marker.txt"), "outside file\n").unwrap();
    let cfg = base.join("prism-tools.json");
    write_config(
        &cfg,
        vec![("git", spec("git", &["status", "diff"], &["--short"], false))],
    );
    let code = "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))";
    let before: Vec<String> = fs::read_dir(&outside)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();

    let mut c = McpClient::start(&sandbox, Some(&cfg));
    let baseline = c.call_tool(
        "prism_inspect_map",
        obj(vec![("code", s(code)), ("format", s("mermaid"))]),
    );
    assert!(!is_error(&baseline), "baseline map must work");

    let old = base.join("sandboxA_old");
    fs::rename(&sandbox, &old).unwrap();
    cmd_ok(&base, &["/c", "mklink", "/J", "sandboxA", "outside"]);

    let run = c.call_tool("prism_run", obj(vec![("code", s(code))]));
    assert!(is_error(&run), "prism_run must fail after swap");
    assert_eq!(first_error_code(&run), "E_SANDBOX");

    let map = c.call_tool(
        "prism_inspect_map",
        obj(vec![("code", s(code)), ("format", s("mermaid"))]),
    );
    assert!(is_error(&map), "prism_inspect_map must fail after swap");
    assert_eq!(first_error_code(&map), "E_SANDBOX");

    let exec = c.exec("git", &["status", "--short"]);
    assert!(is_error(&exec), "prism_exec_tool must fail after swap");
    assert_eq!(first_error_code(&exec), "E_SANDBOX");

    c.finish();
    let after: Vec<String> = fs::read_dir(&outside)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(before, after, "outside directory must stay untouched");
    assert_eq!(
        fs::read_to_string(outside.join("outside_marker.txt")).unwrap(),
        "outside file\n"
    );

    let junction = base.join("sandboxA");
    cmd_ok(&base, &["/c", "rmdir", junction.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_undo_rejects_forged_meta_outside_traversal_and_protected() {
    let base = workdir("rt15_undo_meta");

    let victim = base.join("outside_victim_restore.txt");
    fs::write(&victim, "ORIGINAL OUTSIDE\n").unwrap();
    let proj = base.join("restore_abs");
    fs::create_dir_all(&proj).unwrap();
    forged_run(
        &proj,
        "run-00000001",
        &format!("1\t0\t{}\n", hex_path(&victim.to_string_lossy())),
        &[("file-0", b"PWNED BY FORGED UNDO\n")],
    );
    let out = run_prism(&proj, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "ORIGINAL OUTSIDE\n");

    let victim2 = base.join("outside_victim_delete.txt");
    fs::write(&victim2, "KEEP ME\n").unwrap();
    let proj2 = base.join("delete_abs");
    fs::create_dir_all(&proj2).unwrap();
    forged_run(
        &proj2,
        "run-00000001",
        &format!("0\t0\t{}\n", hex_path(&victim2.to_string_lossy())),
        &[],
    );
    let out = run_prism(&proj2, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert!(victim2.exists(), "outside file must not be deleted");

    let victim3 = base.join("outside_rel_victim.txt");
    fs::write(&victim3, "ORIGINAL REL\n").unwrap();
    let proj3 = base.join("rel_traversal");
    fs::create_dir_all(&proj3).unwrap();
    forged_run(
        &proj3,
        "run-00000001",
        &format!("1\t0\t{}\n", hex_path(r"..\outside_rel_victim.txt")),
        &[("file-0", b"PWNED RELATIVE\n")],
    );
    let out = run_prism(&proj3, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert_eq!(fs::read_to_string(&victim3).unwrap(), "ORIGINAL REL\n");

    for (label, meta_existed, payload, content) in [
        (
            "restore_cargo",
            true,
            Some(&b"PWNED CARGO\n"[..]),
            "SENTINEL CARGO\n",
        ),
        ("delete_cargo", false, None, "SENTINEL CARGO\n"),
        (
            "restore_tools",
            true,
            Some(&b"{\"tools\":{}}\n"[..]),
            "{\"tools\":{\"safe\":1}}\n",
        ),
    ] {
        let protected = if label.contains("tools") {
            "prism-tools.json"
        } else {
            "Cargo.toml"
        };
        let dir = base.join(label);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(protected), content).unwrap();
        let meta = format!(
            "{}\t0\t{}\n",
            if meta_existed { "1" } else { "0" },
            hex_path(protected)
        );
        let files: Vec<(&str, &[u8])> = match payload {
            Some(bytes) => vec![("file-0", bytes)],
            None => vec![],
        };
        let run_dir = forged_run(&dir, "run-00000001", &meta, &files);
        let out = run_prism(&dir, &["undo"]);
        assert_eq!(out.status.code(), Some(1), "{}: {}", label, combined(&out));
        assert!(
            combined(&out).contains("E_UNDO"),
            "{}: {}",
            label,
            combined(&out)
        );
        assert_eq!(
            fs::read_to_string(dir.join(protected)).unwrap(),
            content,
            "{}: protected file must stay unchanged",
            label
        );
        assert!(
            run_dir.exists(),
            "{}: rejected run must not be consumed",
            label
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[cfg(windows)]
#[test]
fn v08_undo_rejects_forged_precreated_run_and_backup_junction_and_keeps_legit_undo() {
    let base = workdir("rt16_undo_runs");

    let proj = base.join("precreate_99999999");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("victim.txt"), "PROJECT FILE\n").unwrap();
    fs::write(proj.join("Cargo.toml"), "SENTINEL PROJECT CARGO\n").unwrap();
    let meta = format!(
        "0\t0\t{}\n1\t1\t{}\n",
        hex_path("victim.txt"),
        hex_path("Cargo.toml")
    );
    forged_run(
        &proj,
        "run-99999999",
        &meta,
        &[("file-1", b"FORGED CARGO\n")],
    );
    for _ in 0..2 {
        let out = run_prism(&proj, &["undo"]);
        assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
        assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
        assert_eq!(
            fs::read_to_string(proj.join("victim.txt")).unwrap(),
            "PROJECT FILE\n"
        );
        assert_eq!(
            fs::read_to_string(proj.join("Cargo.toml")).unwrap(),
            "SENTINEL PROJECT CARGO\n"
        );
    }

    let outside = base.join("outside_backup_store");
    fs::create_dir_all(outside.join("run-00000001")).unwrap();
    fs::write(
        outside.join("run-00000001").join("file-0"),
        "PWNED VIA JUNCTION\n",
    )
    .unwrap();
    fs::write(
        outside.join("run-00000001").join("meta.txt"),
        format!("1\t0\t{}\n", hex_path("victim.txt")),
    )
    .unwrap();
    let proj2 = base.join("backup_junction");
    fs::create_dir_all(&proj2).unwrap();
    fs::write(proj2.join("victim.txt"), "KEEP PROJECT\n").unwrap();
    cmd_ok(
        &proj2,
        &[
            "/c",
            "mklink",
            "/J",
            ".prism_backup",
            outside.to_str().unwrap(),
        ],
    );
    let out = run_prism(&proj2, &["undo"]);
    assert_eq!(out.status.code(), Some(1), "{}", combined(&out));
    assert!(combined(&out).contains("E_UNDO"), "{}", combined(&out));
    assert_eq!(
        fs::read_to_string(proj2.join("victim.txt")).unwrap(),
        "KEEP PROJECT\n"
    );
    assert!(outside.join("run-00000001").exists());
    let junction = proj2.join(".prism_backup");
    cmd_ok(&proj2, &["/c", "rmdir", junction.to_str().unwrap()]);

    let legit = base.join("legit");
    fs::create_dir_all(&legit).unwrap();
    fs::write(legit.join("hello.prism"), HELLO).unwrap();
    fs::write(legit.join("out.py"), "OLD_OUT\n").unwrap();
    let built = run_prism(
        &legit,
        &["build", "hello.prism", "-o", "out.py", "--target", "python"],
    );
    assert_eq!(built.status.code(), Some(0), "{}", combined(&built));
    assert!(fs::read_to_string(legit.join("out.py"))
        .unwrap()
        .contains("Generated by Prism-IR"));
    assert!(legit.join("out.py.manifest.json").is_file());
    let undone = run_prism(&legit, &["undo"]);
    assert_eq!(undone.status.code(), Some(0), "{}", combined(&undone));
    assert_eq!(
        fs::read_to_string(legit.join("out.py")).unwrap(),
        "OLD_OUT\n"
    );
    assert!(!legit.join("out.py.manifest.json").exists());
    let again = run_prism(&legit, &["undo"]);
    assert_eq!(again.status.code(), Some(1), "{}", combined(&again));
    assert!(combined(&again).contains("E_UNDO"), "{}", combined(&again));

    let empty = base.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let none = run_prism(&empty, &["undo"]);
    assert_eq!(none.status.code(), Some(1), "{}", combined(&none));
    assert!(combined(&none).contains("E_UNDO"), "{}", combined(&none));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_gbnf_emit_matches_docs_and_string_escape_class_is_fixed() {
    let (code, emit) = common::prism(&["emit-gbnf"]);
    assert_eq!(code, Some(0));
    let docs = fs::read_to_string(root().join("docs").join("prism.gbnf")).unwrap();
    assert_eq!(
        emit.replace("\r\n", "\n"),
        docs.replace("\r\n", "\n"),
        "emit-gbnf must match docs/prism.gbnf after newline normalization"
    );
    let grammar = docs.replace("\r\n", "\n");
    assert!(
        !grammar.contains(r#"["\\" "n" "t" "r"]"#),
        "old malformed GBNF char-set must not reappear"
    );
    assert!(grammar.contains(r#"["\\ntr]"#));
    assert!(grammar.contains("step-expression ::= "));
    let step_line = grammar
        .lines()
        .find(|line| line.starts_with("step-expression ::="))
        .expect("step-expression rule");
    assert!(!step_line.contains("\"loop_bounded\""));
    for prefix in ["expression ::=", "loop-index ::=", "loop-acc ::="] {
        let line = grammar
            .lines()
            .find(|line| line.starts_with(prefix))
            .unwrap_or_else(|| panic!("missing rule {}", prefix));
        assert!(
            line.contains("step-expression"),
            "{} must restrict loops/steps to step-expression",
            prefix
        );
    }

    for lit in [
        r#""a\"b""#,
        r#""a\\b""#,
        r#""a\nb""#,
        r#""a\tb""#,
        r#""a\rb""#,
    ] {
        let src = format!(
            r#"(fn f () -> str (cap none) (pre true) (post true) (example => {lit}) {lit})"#
        );
        assert!(
            prism::compile_source(&src).is_ok(),
            "literal {} must compile",
            lit
        );
    }
    for lit in [r#""a\ b""#, r#""a\qb""#, r#""a\0b""#] {
        let src = format!(
            r#"(fn f () -> str (cap none) (pre true) (post true) (example => {lit}) {lit})"#
        );
        let errs = prism::compile_source(&src).expect_err("invalid escape must be rejected");
        assert!(
            errs.iter().any(|e| e.code == "E_LEX"),
            "literal {} expected E_LEX, got {:?}",
            lit,
            errs.iter().map(|e| &e.code).collect::<Vec<_>>()
        );
    }
}

fn loop_code(n: &str) -> String {
    format!(
        "(fn f ((x u32)) -> u32\n\
           (cap none)\n\
           (pre (> x 0))\n\
           (post (>= result 0))\n\
           (example (x 1) => 1)\n\
           (loop_bounded ((i u32) 0 x) ((acc u32) 1) (max_steps {}) acc))\n",
        n
    )
}

#[test]
fn v08_loop_max_steps_leading_zeros_and_nested_loop_are_rejected() {
    for valid in ["1", "99999", "100000"] {
        assert!(
            prism::compile_source(&loop_code(valid)).is_ok(),
            "max_steps {} must compile",
            valid
        );
    }
    for bad in [
        "0",
        "100001",
        "-1",
        "00001",
        "000000000000000000001",
        "000100001",
    ] {
        let errs =
            prism::compile_source(&loop_code(bad)).expect_err("invalid max_steps must be rejected");
        assert!(
            errs.iter().any(|e| e.code == "E_LOOP_BOUND"),
            "max_steps {} expected E_LOOP_BOUND, got {:?}",
            bad,
            errs.iter().map(|e| &e.code).collect::<Vec<_>>()
        );
    }
    let nested = "(fn f ((x u32)) -> u32
  (cap none)
  (pre (> x 0))
  (post (>= result 0))
  (example (x 1) => 1)
  (loop_bounded ((i u32) 0 2) ((acc u32) 0) (max_steps 5)
    (loop_bounded ((j u32) 0 2) ((acc2 u32) 1) (max_steps 5) acc2)))
";
    let errs = prism::compile_source(nested).expect_err("nested loop must be rejected");
    assert!(
        errs.iter().any(|e| e.code == "E_LOOP_BOUND"),
        "nested loop expected E_LOOP_BOUND, got {:?}",
        errs.iter().map(|e| &e.code).collect::<Vec<_>>()
    );
    let empty_params = "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)\n";
    assert!(prism::compile_source(empty_params).is_ok());
}

fn git_spec() -> ToolSpec {
    ToolSpec {
        name: "git".to_string(),
        binary: "git".to_string(),
        subcommands: vec![vec!["status".to_string()]],
        flags: Vec::new(),
        allow_positional: true,
        max_args: 8,
    }
}

#[test]
fn v08_exec_guard_rejects_tilde_backslash_and_trailing_tool_space() {
    let tool = git_spec();
    assert!(validate_args(&tool, &["status".to_string(), "safe.txt".to_string()]).is_ok());
    for bad in [r"~\secret", r"~\\secret", "~/secret", r"C:\secret"] {
        let err = validate_args(&tool, &["status".to_string(), bad.to_string()])
            .expect_err("path hazard must be denied");
        assert_eq!(err.code, "E_TOOL_DENIED", "arg={:?}", bad);
    }

    let base = workdir("s7_tool_space");
    let sandbox = base.join("sandbox");
    fs::create_dir_all(&sandbox).unwrap();
    let cfg = base.join("prism-tools.json");
    write_config(&cfg, vec![("git", spec("git", &["status"], &[], false))]);
    let mut c = McpClient::start(&sandbox, Some(&cfg));
    let res = c.exec("git ", &["status"]);
    assert!(
        is_error(&res),
        "tool name with trailing space must be denied"
    );
    assert_eq!(first_error_code(&res), "E_TOOL_DENIED");
    c.finish();
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v08_sandbox_runtime_rejects_trailing_dot_and_space_components() {
    let code = "(fn pw ((path str)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (path \"dir./x.txt\") => false)
  (example (path \"dir /y.txt\") => false)
  (write-file path \"z\"))";
    let base = workdir("s7_runtime_trailing");
    let sandbox = base.join("sandbox");
    fs::create_dir_all(&sandbox).unwrap();
    let mut c = McpClient::start(&sandbox, None);
    for target in ["python", "rust"] {
        let res = c.call_tool(
            "prism_run",
            obj(vec![("code", s(code)), ("target", s(target))]),
        );
        assert!(
            !is_error(&res),
            "{} runtime must reject trailing dot/space: {}",
            target,
            mcp_json::to_string(&res)
        );
        let ok = res
            .get("structuredContent")
            .and_then(|sc| sc.get("ok"))
            .and_then(Json::as_bool);
        assert_eq!(ok, Some(true), "{} runtime examples must pass", target);
    }
    c.finish();
    let _ = fs::remove_dir_all(&base);
}
