//! Block 2 regression tests: taint sequencing, cross-tool taint/fuel lock,
//! snapshot rollback, exec timeout, prism-tools schema, JSON-RPC lifecycle.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use prism::mcp_json::{self, obj, s, Json};
use prism::mcp_tools::ToolContext;
use prism::shell_state::ShellSession;

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prism_block2_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sandbox").join("stdlib")).unwrap();
    dir
}

fn session(dir: &Path) -> (PathBuf, ShellSession) {
    let canon = prism::sandbox_guard::validate_sandbox_dir(&dir.join("sandbox")).unwrap();
    let id = prism::sandbox_guard::capture_sandbox_identity(&canon).unwrap();
    let shell = ShellSession::new(canon.clone(), id, true, "stdlib".to_string(), None);
    (canon, shell)
}

fn ctx(canon: &Path, shell: &ShellSession) -> ToolContext {
    ToolContext {
        sandbox_root: canon.to_path_buf(),
        sandbox_id: shell.sandbox_id,
        python: ("python".to_string(), Vec::new()),
        default_lib: "stdlib".to_string(),
        exec_tools: None,
    }
}

fn step(shell: &mut ShellSession, input: &str) -> Json {
    mcp_json::parse(&shell.step(input)).expect("shell step JSON")
}

fn code_of(j: &Json) -> &str {
    j.get("code").and_then(Json::as_str).unwrap_or("")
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

fn outcome_code(structured: &Json) -> String {
    structured
        .get("errors")
        .and_then(Json::as_arr)
        .and_then(|errors| errors.first())
        .and_then(|error| error.get("code"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

#[test]
fn block2_taint_sequencing_implicit_flows() {
    let cases = [
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (or (== (read-file "notes/in.txt") "go") (write-file "notes/out.txt" "x")))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (let ((x bool (if (== (read-file "notes/in.txt") "go") (ret true) false))) (write-file "notes/out.txt" "x")))"#,
        r#"(fn w () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" "x")) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (== (read-file "notes/in.txt") "go") (call w) true))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (file-exists "notes/in.txt") (write-file "notes/out.txt" "x") true))"#,
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (if (write-file "notes/a.txt" (read-file "notes/in.txt")) (write-file "notes/b.txt" "x") true))"#,
    ];
    for src in cases {
        match prism::compile_source(src) {
            Ok(_) => panic!("tainted sequencing accepted: {}", src),
            Err(diags) => assert!(
                diags.iter().any(|d| d.code == "E_TAINT_IMPLICIT"),
                "{} -> {:?}",
                src,
                diags.iter().map(|d| &d.code).collect::<Vec<_>>()
            ),
        }
    }
    let ok = r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" (read-file "notes/in.txt")))"#;
    assert!(prism::compile_source(ok).is_ok());
}

#[test]
fn block2_v10_taint_sequencing_callbacks_containers_index_default_loop_call() {
    let cases = [
        // map callback over a tainted container, then a controlled write.
        r#"(fn idb ((x bool)) -> bool (cap none) (pre true) (post true) (example (x true) => true) (example (x false) => false) x) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (let ((b bool (== (read-file "notes/in.txt") "go")) (a (arr bool 2) (array-cap 2 b false))) (if (get-or (map idb a) 0 false) (write-file "notes/out.txt" "x") true)))"#,
        // filter predicate/container taint through the resulting length.
        r#"(fn idb ((x bool)) -> bool (cap none) (pre true) (post true) (example (x true) => true) (example (x false) => false) x) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (let ((b bool (== (read-file "notes/in.txt") "go")) (a (arr bool 2) (array-cap 2 b false))) (if (== (len (filter idb a)) 2) (write-file "notes/out.txt" "x") true)))"#,
        // fold accumulator callback over a tainted container.
        r#"(fn orb ((acc bool) (x bool)) -> bool (cap none) (pre true) (post true) (example (acc false) (x true) => true) (example (acc false) (x false) => false) (or acc x)) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (let ((b bool (== (read-file "notes/in.txt") "go")) (a (arr bool 2) (array-cap 2 b false))) (if (fold orb false a) (write-file "notes/out.txt" "x") true)))"#,
        // Tainted index into set-or, read back through get-or.
        r#"(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (let ((b bool (== (read-file "notes/in.txt") "go")) (a (arr bool 2) (array-cap 2 true false))) (if (get-or (set-or a (if b 0 1) true) 0 false) (write-file "notes/out.txt" "x") true)))"#,
        // Write in a get-or default controlled by a tainted index parameter.
        r#"(fn pick ((i u32)) -> bool (cap fs_write) (pre true) (post true) (example (i 0) => true) (example (i 1) => true) (let ((a (arr bool 2) (array-cap 2 true false))) (get-or a i (write-file "notes/out.txt" "x")))) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (call pick (if (== (read-file "notes/in.txt") "go") 0 1)))"#,
        // Write in a get-or default controlled by a tainted container parameter.
        r#"(fn pick ((a (arr bool 2))) -> bool (cap fs_write) (pre true) (post true) (example (a (array-cap 2 true false)) => true) (example (a (array-cap 2 false false)) => true) (get-or a 0 (write-file "notes/out.txt" "x"))) (fn mk () -> (arr bool 2) (cap fs_read) (pre true) (post true) (example => (array-cap 2 true false)) (example => (array-cap 2 false false)) (array-cap 2 (== (read-file "notes/in.txt") "go") false)) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (call pick (call mk)))"#,
        // Write in a byte-at-or default controlled by tainted bytes/index.
        r#"(fn pick ((b (bytes 2)) (i u32)) -> u8 (cap fs_write) (pre true) (post true) (example (b b"AB") (i 0) => 65) (example (b b"AB") (i 9) => 1) (byte-at-or b i (to-u8 (if (write-file "notes/out.txt" "x") 1 0)))) (fn f () -> u8 (cap fs_write) (pre true) (post true) (example => 65) (example => 1) (call pick (if (== (read-file "notes/in.txt") "go") b"AB" b"CD") (if (== (read-file "notes/in.txt") "go") 0 9)))"#,
        // Tainted loop bound controlling a write in the step.
        r#"(fn f () -> u32 (cap fs_write) (pre true) (post true) (example => 1) (example => 0) (loop_bounded ((i u32) 0 (if (== (read-file "notes/in.txt") "go") 2 0)) ((acc u32) 0) (max_steps 10) (+ acc (if (write-file "notes/out.txt" "x") 1 0))))"#,
        // Call to a writer inside a tainted branch.
        r#"(fn emit () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (write-file "notes/out.txt" "x")) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (if (== (read-file "notes/in.txt") "go") (call emit) true))"#,
        // Tainted call result used as the write condition.
        r#"(fn probe () -> bool (cap fs_read) (pre true) (post true) (example => true) (example => false) (== (read-file "notes/in.txt") "go")) (fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (example => true) (if (call probe) (write-file "notes/out.txt" "x") true))"#,
    ];
    for src in cases {
        let checked = prism::v10::check::check_source(prism::v10::profile::Profile::V10, src, None);
        assert!(
            checked
                .diagnostics
                .iter()
                .any(|d| d.code == "E_TAINT_IMPLICIT"),
            "{} -> {:?}",
            src,
            checked
                .diagnostics
                .iter()
                .map(|d| &d.code)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn block2_run_ir_and_failed_read_taint_and_fuel() {
    let dir = workdir("run_ir");
    let (_canon, mut shell) = session(&dir);
    let r = step(&mut shell, &format!("(step (run-ir {:?}))", "(fn broken"));
    assert_eq!(r.get("status").and_then(Json::as_str), Some("error"));
    assert!(bool_field(&r, "tainted"), "{:?}", r);
    assert_eq!(num_field(&r, "fuel_left"), Some(498_000));
    let w = step(&mut shell, "(step (write-file \"b.txt\" \"x\"))");
    assert_eq!(code_of(&w), "E_SESSION_TAINT");
    let again = step(&mut shell, &format!("(step (run-ir {:?}))", "(fn broken"));
    assert_eq!(code_of(&again), "E_SESSION_TAINT");
    assert_eq!(num_field(&again, "fuel_left"), Some(498_000));

    let dir = workdir("failed_read");
    let (_canon, mut shell) = session(&dir);
    let r = step(&mut shell, "(step (read-file \"missing.txt\"))");
    assert_eq!(code_of(&r), "E_IO");
    assert!(bool_field(&r, "tainted"), "{:?}", r);
    assert_eq!(num_field(&r, "fuel_left"), Some(499_900));
}

#[test]
fn block2_protected_path_precedes_taint_gate() {
    let dir = workdir("protected_first");
    let (_canon, mut shell) = session(&dir);
    assert_eq!(
        step(&mut shell, "(step (write-file \"a.txt\" \"hi\"))")
            .get("status")
            .and_then(Json::as_str),
        Some("ok")
    );
    assert!(bool_field(
        &step(&mut shell, "(step (read-file \"a.txt\"))"),
        "tainted"
    ));
    let protected = step(&mut shell, "(step (write-file \"Cargo.toml\" \"x\"))");
    assert_eq!(code_of(&protected), "E_PROTECTED_PATH", "{:?}", protected);
    let normal = step(&mut shell, "(step (write-file \"b.txt\" \"x\"))");
    assert_eq!(code_of(&normal), "E_SESSION_TAINT");
}

#[test]
fn block2_cross_tool_taint_and_fuel_lock() {
    let dir = workdir("cross_tool");
    let (canon, mut shell) = session(&dir);
    let context = ctx(&canon, &shell);

    let unknown = prism::mcp_policy::tool_run(
        &context,
        &mut shell,
        &obj(vec![("code", s("(fn broken")), ("bogus", s("x"))]),
    )
    .unwrap();
    assert_eq!(outcome_code(&unknown.structured), "E_TOOL_ARGS");
    assert_eq!(shell.fuel_left, 500_000);

    let run =
        prism::mcp_policy::tool_run(&context, &mut shell, &obj(vec![("code", s("(fn broken"))]))
            .unwrap();
    assert!(run.is_error);
    assert_eq!(shell.fuel_left, 498_000);
    assert!(!shell.tainted);

    shell.tainted = true;
    let blocked_run =
        prism::mcp_policy::tool_run(&context, &mut shell, &obj(vec![("code", s("(fn broken"))]))
            .unwrap();
    assert_eq!(outcome_code(&blocked_run.structured), "E_SESSION_TAINT");
    let blocked_exec =
        prism::mcp_policy::tool_exec(&context, &mut shell, &obj(vec![("tool", s("python"))]))
            .unwrap();
    assert_eq!(outcome_code(&blocked_exec.structured), "E_SESSION_TAINT");
    assert_eq!(shell.fuel_left, 498_000);

    // Undo is gated by taint like shell undo-session; the denial is free.
    let undo = prism::mcp_policy::tool_undo(&context, &mut shell, &obj(vec![])).unwrap();
    assert_eq!(outcome_code(&undo.structured), "E_SESSION_TAINT");
    assert_eq!(shell.fuel_left, 498_000);

    shell.tainted = false;
    let undo = prism::mcp_policy::tool_undo(&context, &mut shell, &obj(vec![])).unwrap();
    assert!(undo.is_error);
    assert_eq!(shell.fuel_left, 497_900);

    // A denied (unspawned) exec is free and does not taint.
    let denied =
        prism::mcp_policy::tool_exec(&context, &mut shell, &obj(vec![("tool", s("python"))]))
            .unwrap();
    assert_eq!(outcome_code(&denied.structured), "E_TOOL_DENIED");
    assert_eq!(shell.fuel_left, 497_900);
    assert!(!shell.tainted);
}

#[test]
fn block2_authored_vs_external_run_file_taint() {
    let dir = workdir("authored");
    let (canon, mut shell) = session(&dir);
    let context = ctx(&canon, &shell);
    fs::write(canon.join("external.prism"), "(fn broken").unwrap();
    let external = prism::mcp_policy::tool_run(
        &context,
        &mut shell,
        &obj(vec![("file", s("external.prism"))]),
    )
    .unwrap();
    assert!(external.is_error);
    assert!(shell.tainted);
    assert_eq!(shell.fuel_left, 498_000);

    let (_canon, mut shell) = session(&dir);
    let written = step(
        &mut shell,
        &format!("(step (write-file \"module.prism\" {:?}))", "(fn broken"),
    );
    assert_eq!(written.get("status").and_then(Json::as_str), Some("ok"));
    let authored = prism::mcp_policy::tool_run(
        &context,
        &mut shell,
        &obj(vec![("file", s("module.prism"))]),
    )
    .unwrap();
    assert!(authored.is_error);
    assert!(!shell.tainted);
    assert_eq!(shell.fuel_left, 497_900);
}

#[test]
fn block2_exec_taint_locks_repeat_exec_write_run_ir_and_undo() {
    let dir = workdir("exec_repeat");
    let (canon, mut shell) = session(&dir);
    let cfg = dir.join("prism-tools.json");
    fs::write(
        &cfg,
        r#"{"timeout_ms":5000,"max_output_bytes":65536,"require_os_sandbox":false,"tools":{"python":{"binary":"python","subcommands":[["--version"]],"flags":[],"allow_positional":false,"max_args":4}}}"#,
    )
    .unwrap();
    let mut context = ctx(&canon, &shell);
    context.exec_tools = Some(prism::exec_guard::load_config(&cfg, &canon).unwrap());
    let args = obj(vec![
        ("tool", s("python")),
        ("args", prism::mcp_json::arr(vec![s("--version")])),
    ]);
    let first = prism::mcp_policy::tool_exec(&context, &mut shell, &args).unwrap();
    assert!(!first.is_error, "{:?}", first.structured);
    assert_eq!(mcp_json::parse(&first.text).unwrap(), first.structured);
    assert!(shell.tainted);
    assert_eq!(shell.fuel_left, 499_000);
    let second = prism::mcp_policy::tool_exec(&context, &mut shell, &args).unwrap();
    assert_eq!(outcome_code(&second.structured), "E_SESSION_TAINT");
    assert_eq!(shell.fuel_left, 499_000);
    assert_eq!(
        code_of(&step(&mut shell, "(step (write-file \"b.txt\" \"x\"))")),
        "E_SESSION_TAINT"
    );
    assert_eq!(
        code_of(&step(&mut shell, "(step (run-ir \"(fn broken\"))")),
        "E_SESSION_TAINT"
    );
    let undo = prism::mcp_policy::tool_undo(&context, &mut shell, &obj(vec![])).unwrap();
    assert_eq!(outcome_code(&undo.structured), "E_SESSION_TAINT");
    assert_eq!(shell.fuel_left, 499_000);
}

#[test]
fn block2_append_authored_provenance_and_undo_error_retention() {
    let dir = workdir("append_authored");
    let (canon, mut shell) = session(&dir);
    let context = ctx(&canon, &shell);
    fs::write(canon.join("external.prism"), "(fn broken").unwrap();
    assert_eq!(
        step(&mut shell, "(step (append-file \"external.prism\" \"x\"))")
            .get("status")
            .and_then(Json::as_str),
        Some("ok")
    );
    assert!(!shell.is_authored_file("external.prism"));
    let external = prism::mcp_policy::tool_run(
        &context,
        &mut shell,
        &obj(vec![("file", s("external.prism"))]),
    )
    .unwrap();
    assert!(external.is_error);
    assert!(shell.tainted);

    let (_canon, mut shell) = session(&dir);
    assert_eq!(
        step(
            &mut shell,
            &format!("(step (write-file \"module.prism\" {:?}))", "(fn broken")
        )
        .get("status")
        .and_then(Json::as_str),
        Some("ok")
    );
    assert_eq!(
        step(&mut shell, "(step (append-file \"module.prism\" \"x\"))")
            .get("status")
            .and_then(Json::as_str),
        Some("ok")
    );
    assert!(shell.is_authored_file("module.prism"));
    let undo = prism::mcp_policy::tool_undo(&context, &mut shell, &obj(vec![])).unwrap();
    assert!(undo.is_error);
    assert!(shell.is_authored_file("module.prism"));
    assert_eq!(shell.fuel_left, 499_700);
    fs::write(canon.join("module.prism"), "changed").unwrap();
    assert_eq!(
        step(&mut shell, "(step (append-file \"module.prism\" \"y\"))")
            .get("status")
            .and_then(Json::as_str),
        Some("ok")
    );
    assert!(!shell.is_authored_file("module.prism"));
    assert_eq!(
        step(
            &mut shell,
            "(step (append-file \"new.prism\" \"(fn broken\"))"
        )
        .get("status")
        .and_then(Json::as_str),
        Some("ok")
    );
    assert!(shell.is_authored_file("new.prism"));
}

#[test]
fn block2_failed_snapshot_rollback() {
    let dir = workdir("snapshot");
    let (canon, mut shell) = session(&dir);
    fs::write(canon.join("a.txt"), "orig").unwrap();
    let path = shell.resolve_path("a.txt").unwrap();
    let key = shell.record_original("a.txt", &path).unwrap().unwrap();
    assert_eq!(shell.snapshots.len(), 1);
    assert_eq!(shell.snapshot_bytes, 4);
    shell.rollback_snapshot(&key);
    assert!(shell.snapshots.is_empty());
    assert_eq!(shell.snapshot_bytes, 0);
    assert!(shell.record_original("a.txt", &path).unwrap().is_some());

    let (_canon, mut shell) = session(&dir);
    fs::write(canon.join("blocker"), "file").unwrap();
    let failed = step(&mut shell, "(step (write-file \"blocker/out.txt\" \"x\"))");
    assert_eq!(failed.get("status").and_then(Json::as_str), Some("error"));
    assert!(shell.snapshots.is_empty(), "{:?}", shell.snapshots);
    assert_eq!(shell.snapshot_bytes, 0);
}

fn load_config_err(dir: &Path, canon: &Path, text: &str) -> String {
    let cfg = dir.join("prism-tools.json");
    fs::write(&cfg, text).unwrap();
    match prism::exec_guard::load_config(&cfg, canon) {
        Ok(_) => panic!("config accepted: {}", text),
        Err(d) => d.code,
    }
}

#[test]
fn block2_prism_tools_schema_fails_closed() {
    let dir = workdir("schema");
    let (canon, _shell) = session(&dir);
    let cases = [
        r#"{"bogus":1,"tools":{}}"#,
        r#"{"timeout_ms":"200","tools":{}}"#,
        r#"{"timeout_ms":200,"timeout_ms":300,"tools":{}}"#,
        r#"{"tools":{"python":{"binary":"python","bogus":1}}}"#,
        r#"{"tools":{"python":{"binary":"python","command":"python"}}}"#,
        r#"{"tools":{"python":{"name":"other","binary":"python"}}}"#,
        r#"{"tools":[{"name":"python","binary":"python"},{"name":"python","binary":"python"}]}"#,
        r#"{"timeout_ms":9,"tools":{}}"#,
        r#"{"timeout_ms":60001,"tools":{}}"#,
        r#"{"timeout_ms":null,"tools":{}}"#,
        r#"{"max_output_bytes":15,"tools":{}}"#,
        r#"{"max_output_bytes":65537,"tools":{}}"#,
        r#"{"tools":{"python":{"binary":"python","max_args":65}}}"#,
        r#"{"tools":{"python":{"binary":"python","max_args":-1}}}"#,
        r#"{"tools":{"python":{"binary":"python","max_args":1.5}}}"#,
        r#"{"tools":{"python":{"binary":"python","max_args":null}}}"#,
    ];
    for text in cases {
        assert_eq!(
            load_config_err(&dir, &canon, text),
            "E_UNSAFE_TOOL_CONFIG",
            "{}",
            text
        );
    }
}

#[test]
fn block2_exec_timeout_kills_process() {
    let dir = workdir("timeout");
    let (canon, shell) = session(&dir);
    fs::write(
        canon.join("test_sleep.py"),
        "import time, unittest\nclass Sleepy(unittest.TestCase):\n    def test_sleep(self):\n        time.sleep(5)\n",
    )
    .unwrap();
    let cfg = dir.join("prism-tools.json");
    fs::write(
        &cfg,
        r#"{"timeout_ms":200,"max_output_bytes":65536,"require_os_sandbox":false,"tools":{"python":{"binary":"python","subcommands":[["-m","unittest"]],"flags":["-q"],"allow_positional":true,"max_args":16}}}"#,
    )
    .unwrap();
    let config = prism::exec_guard::load_config(&cfg, &canon).unwrap();
    let args: Vec<String> = ["-m", "unittest", "-q", "test_sleep"]
        .iter()
        .map(|a| a.to_string())
        .collect();
    let start = Instant::now();
    let out = prism::exec_guard::exec_tool_in_sandbox(
        &config,
        &canon,
        &shell.sandbox_id,
        "python",
        &args,
    )
    .unwrap();
    assert!(out.timed_out, "{:?}", out.exit_code);
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn block2_exec_normal_completion_kills_grandchild_pipe_holder() {
    let dir = workdir("grandchild");
    let (canon, shell) = session(&dir);
    fs::write(
        canon.join("test_daemon.py"),
        "import subprocess, sys, unittest\nclass Daemon(unittest.TestCase):\n    def test_daemon(self):\n        subprocess.Popen([sys.executable, '-c', \"import time; time.sleep(1); open('grandchild_marker.txt', 'w').write('x')\"])\n",
    )
    .unwrap();
    let cfg = dir.join("prism-tools.json");
    fs::write(
        &cfg,
        r#"{"timeout_ms":5000,"max_output_bytes":65536,"require_os_sandbox":false,"tools":{"python":{"binary":"python","subcommands":[["-m","unittest"]],"flags":["-q"],"allow_positional":true,"max_args":16}}}"#,
    )
    .unwrap();
    let config = prism::exec_guard::load_config(&cfg, &canon).unwrap();
    let args: Vec<String> = ["-m", "unittest", "-q", "test_daemon"]
        .iter()
        .map(|a| a.to_string())
        .collect();
    let start = Instant::now();
    let out = prism::exec_guard::exec_tool_in_sandbox(
        &config,
        &canon,
        &shell.sandbox_id,
        "python",
        &args,
    )
    .unwrap();
    assert_eq!(out.exit_code, Some(0), "{} {}", out.stdout, out.stderr);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    std::thread::sleep(Duration::from_millis(1300));
    assert!(!canon.join("grandchild_marker.txt").exists());
}

#[test]
fn block2_exec_timeout_kills_grandchild_pipe_holder() {
    let dir = workdir("grandchild_timeout");
    let (canon, shell) = session(&dir);
    fs::write(
        canon.join("test_holder.py"),
        "import subprocess, sys, unittest\nclass Holder(unittest.TestCase):\n    def test_holder(self):\n        subprocess.Popen([sys.executable, '-c', \"import time; time.sleep(30)\"])\n        time.sleep(30)\n",
    )
    .unwrap();
    let cfg = dir.join("prism-tools.json");
    fs::write(
        &cfg,
        r#"{"timeout_ms":300,"max_output_bytes":65536,"require_os_sandbox":false,"tools":{"python":{"binary":"python","subcommands":[["-m","unittest"]],"flags":["-q"],"allow_positional":true,"max_args":16}}}"#,
    )
    .unwrap();
    let config = prism::exec_guard::load_config(&cfg, &canon).unwrap();
    let args: Vec<String> = ["-m", "unittest", "-q", "test_holder"]
        .iter()
        .map(|a| a.to_string())
        .collect();
    let start = Instant::now();
    let out = prism::exec_guard::exec_tool_in_sandbox(
        &config,
        &canon,
        &shell.sandbox_id,
        "python",
        &args,
    )
    .unwrap();
    assert!(out.timed_out, "{:?}", out.exit_code);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "timeout must be bounded even with a grandchild holding pipes: {:?}",
        start.elapsed()
    );
}

#[test]
fn block2_protected_root_relative_and_atomic_parent_cleanup() {
    let dir = workdir("protected_ancestor");
    let root = dir.join(".config").join("sandbox");
    fs::create_dir_all(&root).unwrap();
    let canon = prism::sandbox_guard::validate_sandbox_dir(&root).unwrap();
    let id = prism::sandbox_guard::capture_sandbox_identity(&canon).unwrap();
    let mut shell = ShellSession::new(canon.clone(), id, true, "stdlib".to_string(), None);
    assert_eq!(
        step(&mut shell, "(step (write-file \"a.txt\" \"x\"))")
            .get("status")
            .and_then(Json::as_str),
        Some("ok")
    );
    assert_eq!(
        code_of(&step(
            &mut shell,
            "(step (write-file \".git/config\" \"x\"))"
        )),
        "E_PROTECTED_PATH"
    );
    assert_eq!(
        code_of(&step(
            &mut shell,
            "(step (write-file \"Cargo.toml\" \"x\"))"
        )),
        "E_PROTECTED_PATH"
    );
    let long = canon.join("new").join("nested").join("x".repeat(300));
    assert!(prism::shell_fs::atomic_write(&long, b"x").is_err());
    assert!(!canon.join("new").exists());
}

#[test]
fn block2_null_args_and_denied_probing_are_free() {
    let dir = workdir("null_args");
    let (canon, mut shell) = session(&dir);
    let context = ctx(&canon, &shell);
    let run_null =
        prism::mcp_policy::tool_run(&context, &mut shell, &obj(vec![("code", Json::Null)]))
            .unwrap();
    assert_eq!(outcome_code(&run_null.structured), "E_TOOL_ARGS");
    let run_combo = prism::mcp_policy::tool_run(
        &context,
        &mut shell,
        &obj(vec![
            ("code", s("(fn broken")),
            ("profile", s("sw-gb")),
            ("target", s("python")),
        ]),
    )
    .unwrap();
    assert_eq!(outcome_code(&run_combo.structured), "E_TOOL_ARGS");
    let exec_null = prism::mcp_policy::tool_exec(
        &context,
        &mut shell,
        &obj(vec![("tool", s("python")), ("args", Json::Null)]),
    )
    .unwrap();
    assert_eq!(outcome_code(&exec_null.structured), "E_TOOL_ARGS");
    let map_profile = prism::mcp_policy::tool_inspect_map(
        &context,
        &mut shell,
        &obj(vec![("code", s("(fn broken")), ("profile", s("bogus"))]),
    )
    .unwrap();
    assert_eq!(outcome_code(&map_profile.structured), "E_PROFILE_TARGET");
    let map_null = prism::mcp_policy::tool_inspect_map(
        &context,
        &mut shell,
        &obj(vec![("code", s("(fn broken")), ("format", Json::Null)]),
    )
    .unwrap();
    assert_eq!(outcome_code(&map_null.structured), "E_TOOL_ARGS");
    let shell_null = prism::shell_ops::tool_shell_step(
        &mut shell,
        &obj(vec![
            ("step", s("(step (status))")),
            ("profile", Json::Null),
        ]),
    )
    .unwrap();
    assert_eq!(outcome_code(&shell_null.structured), "E_TOOL_ARGS");
    assert_eq!(
        mcp_json::parse(&shell_null.text).unwrap(),
        shell_null.structured
    );
    assert_eq!(shell.fuel_left, 500_000);
    assert!(!shell.tainted);
}

struct RawClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl RawClient {
    fn start(sandbox: &Path) -> Self {
        let bin = PathBuf::from(env!("CARGO_BIN_EXE_prism-mcp"));
        let mut child = Command::new(bin)
            .args(["--sandbox", sandbox.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn prism-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        RawClient {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.stdin, "{}", line).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Json {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert!(!line.trim().is_empty(), "empty MCP response");
        mcp_json::parse(line.trim()).expect("valid MCP JSON")
    }

    fn finish(mut self) {
        drop(self.stdin);
        assert!(self.child.wait().unwrap().success());
    }
}

fn rpc_error_code(resp: &Json) -> Option<i64> {
    resp.get("error").and_then(|e| num_field(e, "code"))
}

#[test]
fn block2_jsonrpc_lifecycle() {
    let dir = workdir("lifecycle");
    let (_canon, _shell) = session(&dir);
    let mut client = RawClient::start(&dir.join("sandbox"));
    client.send(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32002));
    client.send(
        r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#, 
    );
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32002));
    client.send(r#"{"jsonrpc":"2.0","method":"tools/list","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":4,"id":5,"method":"ping"}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32700));
    client.send(
        r#"{"jsonrpc":"2.0","id":6,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#, 
    );
    let init = client.recv();
    assert!(init.get("result").is_some(), "{:?}", init);
    client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    client.send(r#"{"jsonrpc":"2.0","id":7,"method":"ping","params":{}}"#);
    let ping = client.recv();
    assert_eq!(num_field(&ping, "id"), Some(7));
    assert!(ping.get("result").is_some(), "{:?}", ping);
    client.finish();
}

#[test]
fn block2_jsonrpc_lifecycle_strict_validation() {
    let dir = workdir("lifecycle_strict");
    let (_canon, _shell) = session(&dir);
    let mut client = RawClient::start(&dir.join("sandbox"));
    client.send(r#"{"jsonrpc":"1.0","id":1,"method":"ping","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":null,"method":"ping","params":{}}"#);
    let resp = client.recv();
    assert_eq!(rpc_error_code(&resp), Some(-32600));
    assert_eq!(resp.get("id"), Some(&Json::Null));
    client.send(r#"{"jsonrpc":"2.0","id":[],"method":"ping","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":[]}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.send(r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.send(
        r#"{"jsonrpc":"2.0","id":4,"method":"initialize","params":{"protocolVersion":null}}"#,
    );
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.send(r#"{"jsonrpc":"2.0","id":"init","method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#);
    let init = client.recv();
    assert_eq!(init.get("id").and_then(Json::as_str), Some("init"));
    assert_eq!(
        init.get("result")
            .and_then(|r| r.get("protocolVersion"))
            .and_then(Json::as_str),
        Some("2024-11-05")
    );
    client.send(r#"{"jsonrpc":"2.0","id":5,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"prism_undo","arguments":{}}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32002));
    client.send(r#"{"jsonrpc":"2.0","id":7,"method":"notifications/initialized"}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":[]}"#);
    client.send(r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"prism_undo","arguments":{}}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32002));
    client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    client.send(r#"{"jsonrpc":"2.0","id":9,"method":"tools/list","params":{}}"#);
    assert!(client.recv().get("result").is_some());
    client.send(r#"{"jsonrpc":"2.0","id":10,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32600));
    client.send(r#"{"jsonrpc":"2.0","id":11,"method":"ping","params":null}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.send(r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"prism_undo","arguments":null}}"#);
    assert_eq!(rpc_error_code(&client.recv()), Some(-32602));
    client.finish();
}
