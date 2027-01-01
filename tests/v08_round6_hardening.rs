//! Round 6 hardening regression tests for Prism-IR v0.8.
//!
//! Covers differential Rust/Python backend defects R1-R4 (negative literal precedence,
//! parallel test ordering, process-global write quota, MCP large-stderr deadlock) and
//! blind path/undo/MCP defects D1-D6 (hardlink runtime escape, junction sandbox root,
//! partial undo, deep JSON stack overflow, lone-surrogate argv panic, leading-zero JSON id).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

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
    let dir = tmp_path(&format!("v08_r6_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn python_invocation() -> (String, Vec<String>) {
    for (exe, args) in [
        ("python", vec![]),
        ("python3", vec![]),
        ("py", vec!["-3.12"]),
        ("py", vec!["-3"]),
    ] {
        let ok = Command::new(exe)
            .args(&args)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return (
                exe.to_string(),
                args.into_iter().map(String::from).collect(),
            );
        }
    }
    panic!("python interpreter not found");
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

fn write_and_build(proj: &Path, src: &str, backend: &str) -> PathBuf {
    fs::create_dir_all(proj).unwrap();
    fs::write(proj.join("prog.prism"), src).unwrap();
    let check = run_prism(proj, &["check", "prog.prism"]);
    assert!(check.status.success(), "check failed: {}", combined(&check));
    let out_name = if backend == "rust" {
        "out.rs"
    } else {
        "out.py"
    };
    let build = run_prism(
        proj,
        &["build", "prog.prism", "-o", out_name, "--target", backend],
    );
    assert!(
        build.status.success(),
        "build {} failed: {}",
        backend,
        combined(&build)
    );
    proj.join(out_name)
}

fn compile_rust_tests(out_rs: &Path) -> PathBuf {
    let exe = out_rs.with_extension("test.exe");
    let out = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(out_rs)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc failed for {}:\n{}",
        out_rs.display(),
        combined(&out)
    );
    exe
}

fn run_python(script: &Path, cwd: &Path) -> Output {
    let (exe, args) = python_invocation();
    Command::new(exe)
        .args(&args)
        .arg(script)
        .current_dir(cwd)
        .output()
        .expect("run python")
}

fn run_generated(backend: &str, out_path: &Path, exe: Option<&Path>, cwd: &Path) -> Output {
    if backend == "rust" {
        Command::new(exe.unwrap())
            .current_dir(cwd)
            .output()
            .expect("run generated rust tests")
    } else {
        run_python(out_path, cwd)
    }
}

fn sandbox_files(dir: &Path) -> BTreeSet<(String, u64)> {
    let sb = dir.join("sandbox");
    let mut files = BTreeSet::new();
    let mut stack = vec![sb];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else { continue };
        for item in rd.flatten() {
            let path = item.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = fs::metadata(&path) {
                let rel = path
                    .strip_prefix(dir.join("sandbox"))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                files.insert((rel, meta.len()));
            }
        }
    }
    files
}

fn json_error_code(resp: &Json) -> Option<&str> {
    resp.get("error")
        .and_then(|e| e.get("code"))
        .map(|c| match c {
            Json::Num(raw) => raw.as_str(),
            _ => "",
        })
}

fn mcp_raw(sandbox: &Path, input: &[u8]) -> (Option<i32>, String, String) {
    let mut child = Command::new(mcp_bin())
        .args(["--sandbox", sandbox.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn prism-mcp");
    {
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(input);
        let _ = stdin.flush();
    }
    let out = child.wait_with_output().expect("wait prism-mcp");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn tool_call_line(id: i64, tool: &str, arguments: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"tools/call\",\"params\":{{\"name\":\"{}\",\"arguments\":{}}}}}",
        id, tool, arguments
    )
}

fn mcp_prism_run(sandbox: &Path, target: &str, code: &str, id: i64) -> (Json, Duration) {
    let init = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\n\
{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n";
    let args = format!(
        "{{\"code\":{},\"target\":\"{}\"}}",
        mcp_json::to_string(&Json::Str(code.to_string())),
        target
    );
    let mut input = String::from(init);
    input.push_str(&tool_call_line(id, "prism_run", &args));
    input.push('\n');
    let start = Instant::now();
    let (code_rc, stdout, stderr) = mcp_raw(sandbox, input.as_bytes());
    let elapsed = start.elapsed();
    assert_eq!(code_rc, Some(0), "mcp stderr: {}", stderr);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 2, "stdout: {}", stdout);
    let resp = mcp_json::parse(lines[1].trim()).expect("valid MCP response");
    (resp, elapsed)
}

#[test]
fn v08_round6_r1_negative_literal_precedence_parity() {
    let src = r#"
(fn add_neg () -> i64
  (cap none) (pre true) (post true) (example => 0)
  (+ -5 5))
(fn sub_neg () -> i64
  (cap none) (pre true) (post true) (example => -8)
  (- -5 3))
(fn mul_neg () -> i64
  (cap none) (pre true) (post true) (example => -14)
  (* -7 2))
"#;
    let base = workdir("r1");
    let cli = base.join("cli");
    let rs = write_and_build(&cli, src, "rust");
    let py = write_and_build(&cli, src, "python");
    let rust_src = fs::read_to_string(&rs).unwrap();
    assert!(
        rust_src.contains("(-5i64).checked_add(5i64)"),
        "negative literal must be parenthesized before checked method call:\n{}",
        rust_src
    );
    assert!(rust_src.contains("(-5i64).checked_sub(3i64)"));
    assert!(
        !rust_src.contains("-5i64.checked_"),
        "unparenthesized negative literal receiver:\n{}",
        rust_src
    );
    let exe = compile_rust_tests(&rs);
    let rdir = base.join("run_rust");
    let pdir = base.join("run_python");
    fs::create_dir_all(&rdir).unwrap();
    fs::create_dir_all(&pdir).unwrap();
    let rr = run_generated("rust", &rs, Some(&exe), &rdir);
    assert!(rr.status.success(), "rust failed: {}", combined(&rr));
    let pr = run_generated("python", &py, None, &pdir);
    assert!(pr.status.success(), "python failed: {}", combined(&pr));
}

#[test]
fn v08_round6_r2_rust_tests_serialized_in_python_order() {
    let mut src = String::new();
    for i in (0..6).rev() {
        src.push_str(&format!(
            "(fn a{}_write () -> bool\n  (cap fs_write) (pre true) (post true) (example => true)\n  (write-file \"shared/a{}.txt\" \"hello\"))\n",
            i, i
        ));
    }
    for i in 0..6 {
        src.push_str(&format!(
            "(fn b{}_read () -> str\n  (cap fs_read) (pre true) (post true) (example => \"hello\")\n  (read-file \"shared/a{}.txt\"))\n",
            i, i
        ));
    }
    let base = workdir("r2");
    let cli = base.join("cli");
    let rs = write_and_build(&cli, &src, "rust");
    let py = write_and_build(&cli, &src, "python");
    let rust_src = fs::read_to_string(&rs).unwrap();
    assert!(rust_src.contains("fn prism_test_order("));
    assert!(rust_src.contains("PRISM_TEST_TURN"));
    let exe = compile_rust_tests(&rs);
    for rep in 0..3 {
        let rdir = base.join(format!("run_rust_{}", rep));
        fs::create_dir_all(&rdir).unwrap();
        let rr = run_generated("rust", &rs, Some(&exe), &rdir);
        assert!(rr.status.success(), "rust rep {}: {}", rep, combined(&rr));
    }
    let rdir1 = base.join("run_rust_single");
    fs::create_dir_all(&rdir1).unwrap();
    let single = Command::new(&exe)
        .arg("--test-threads=1")
        .current_dir(&rdir1)
        .output()
        .expect("run rust single-threaded");
    assert!(
        single.status.success(),
        "rust --test-threads=1: {}",
        combined(&single)
    );
    let pdir = base.join("run_python");
    fs::create_dir_all(&pdir).unwrap();
    let pr = run_generated("python", &py, None, &pdir);
    assert!(pr.status.success(), "python failed: {}", combined(&pr));
}

#[test]
fn v08_round6_r3_total_write_quota_is_process_global() {
    let big = "a".repeat(1_048_576);
    let src = format!(
        r#"(fn big ((n u32)) -> str
  (cap none) (pre true) (post true)
  (example (n 0) => "")
  (if (== n 0) "" "{}"))
(fn wa () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (let ((o1 bool (write-file "big/a1.txt" (call big 1)))
        (o2 bool (write-file "big/a2.txt" (call big 1)))
        (o3 bool (write-file "big/a3.txt" (call big 1))))
    (and o1 (and o2 o3))))
(fn wb () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (let ((o1 bool (write-file "big/b1.txt" (call big 1)))
        (o2 bool (write-file "big/b2.txt" (call big 1)))
        (o3 bool (write-file "big/b3.txt" (call big 1))))
    (and o1 (and o2 o3))))
"#,
        big
    );
    let base = workdir("r3");
    let cli = base.join("cli");
    let rs = write_and_build(&cli, &src, "rust");
    let py = write_and_build(&cli, &src, "python");
    let rust_src = fs::read_to_string(&rs).unwrap();
    assert!(rust_src.contains("PRISM_TOTAL_WRITTEN: std::sync::atomic::AtomicU64"));
    assert!(!rust_src.contains("PRISM_TOTAL_WRITTEN.with"));
    let exe = compile_rust_tests(&rs);
    let rdir = base.join("run_rust");
    let pdir = base.join("run_python");
    fs::create_dir_all(&rdir).unwrap();
    fs::create_dir_all(&pdir).unwrap();
    let rr = run_generated("rust", &rs, Some(&exe), &rdir);
    let pr = run_generated("python", &py, None, &pdir);
    let rtext = combined(&rr);
    let ptext = combined(&pr);
    assert!(!rr.status.success(), "rust quota must fail: {}", rtext);
    assert!(!pr.status.success(), "python quota must fail: {}", ptext);
    assert!(rtext.contains("test_wb_examples"), "{}", rtext);
    assert!(ptext.contains("test_wb_examples"), "{}", ptext);
    let rfiles = sandbox_files(&rdir);
    let pfiles = sandbox_files(&pdir);
    assert_eq!(rfiles.len(), 5, "rust files: {:?}", rfiles);
    assert_eq!(rfiles, pfiles, "sandbox state must match across backends");
    assert!(!rfiles.iter().any(|(name, _)| name == "big/b3.txt"));
}

#[test]
fn v08_round6_r4_mcp_large_stderr_drained_and_parity() {
    let base = workdir("r4");
    let (py, py_args) = python_invocation();
    let mut cmd = Command::new(&py);
    cmd.args(&py_args).args([
        "-c",
        "import sys; sys.stdout.write('O'*200000); sys.stderr.write('E'*200000); sys.exit(3)",
    ]);
    let start = Instant::now();
    let res =
        prism::mcp_exec::run_command(&mut cmd, &base, Duration::from_secs(5)).expect("run_command");
    assert!(!res.timed_out, "large concurrent output deadlocked");
    assert_eq!(res.code, Some(3));
    assert_eq!(res.stdout.len(), 200_000);
    assert_eq!(res.stderr.len(), 200_000);
    assert!(start.elapsed() < Duration::from_secs(4));

    let mut src = String::new();
    for i in 0..67 {
        let body = if i == 66 {
            "x".to_string()
        } else {
            format!("(call c{} x)", i + 1)
        };
        src.push_str(&format!(
            "(fn c{} ((x u32)) -> u32\n  (cap none) (pre true) (post true) (example (x 1) => 1)\n  {})\n",
            i, body
        ));
    }
    for target in ["python", "rust"] {
        let sb = base.join(format!("mcp_sb_{}", target));
        fs::create_dir_all(&sb).unwrap();
        let (resp, elapsed) = mcp_prism_run(&sb, target, &src, 2);
        let result = resp.get("result").expect("tool result");
        assert_eq!(
            result.get("isError").and_then(Json::as_bool),
            Some(true),
            "{}: {:?}",
            target,
            result
        );
        let sc = result.get("structuredContent").expect("structuredContent");
        assert_eq!(
            sc.get("stage").and_then(Json::as_str),
            Some("run"),
            "{}: {:?}",
            target,
            sc
        );
        let codes: Vec<&str> = sc
            .get("errors")
            .and_then(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|e| e.get("code").and_then(Json::as_str))
            .collect();
        assert_eq!(codes, vec!["E_TEST"], "{}: {:?}", target, sc);
        assert!(
            elapsed < Duration::from_secs(10),
            "{} took {:?}",
            target,
            elapsed
        );
    }
}

#[test]
fn v08_round6_d1_hardlink_python_rejects_rust_writes_atomically() {
    let base = workdir("d1");

    // Python backend: every filesystem form rejects a hardlinked target.
    let pproj = base.join("py");
    let pout = base.join("py_outside");
    fs::create_dir_all(pproj.join("sandbox")).unwrap();
    fs::create_dir_all(&pout).unwrap();
    for name in ["hl_a.txt", "hl_e.txt", "hl_r.txt", "hl_w.txt"] {
        fs::write(pout.join(name), "OUTSIDE_ORIG").unwrap();
        fs::hard_link(pout.join(name), pproj.join("sandbox").join(name)).unwrap();
    }
    let py_src = r#"
(fn a_append () -> bool
  (cap fs_write) (pre true) (post true) (example => false)
  (append-file "hl_a.txt" "PWNED"))
(fn b_exists () -> bool
  (cap fs_read) (pre true) (post true) (example => false)
  (file-exists "hl_e.txt"))
(fn c_read () -> str
  (cap fs_read) (pre true) (post true) (example => "")
  (read-file "hl_r.txt"))
(fn d_write () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file "hl_w.txt" "PWNED"))
"#;
    let py = write_and_build(&pproj, py_src, "python");
    let out = run_python(&py, &pproj);
    assert!(out.status.success(), "python: {}", combined(&out));
    for name in ["hl_a.txt", "hl_e.txt", "hl_r.txt", "hl_w.txt"] {
        assert_eq!(
            fs::read_to_string(pout.join(name)).unwrap(),
            "OUTSIDE_ORIG",
            "python changed outside {}",
            name
        );
    }

    // Rust backend: atomic replace means write/append never modify the outside target.
    let rproj = base.join("rust");
    let rout = base.join("rust_outside");
    fs::create_dir_all(rproj.join("sandbox")).unwrap();
    fs::create_dir_all(&rout).unwrap();
    fs::write(rout.join("hl_w.txt"), "OUTSIDE_ORIG").unwrap();
    fs::write(rout.join("hl_a.txt"), "OUTSIDE_ORIG").unwrap();
    fs::hard_link(rout.join("hl_w.txt"), rproj.join("sandbox/hl_w.txt")).unwrap();
    fs::hard_link(rout.join("hl_a.txt"), rproj.join("sandbox/hl_a.txt")).unwrap();
    // Windows generated Rust cannot inspect hardlink count under safe std, so
    // append there is the documented residual: it rewrites atomically without
    // touching the outside target. Unix rejects the hardlinked append.
    let append_expected = if cfg!(windows) { "true" } else { "false" };
    let rs_src = format!(
        r#"
(fn a_write () -> bool
  (cap fs_write) (pre true) (post true) (example => true)
  (write-file "hl_w.txt" "PWNED"))
(fn b_append () -> bool
  (cap fs_write) (pre true) (post true) (example => {})
  (append-file "hl_a.txt" "PWNED"))
"#,
        append_expected
    );
    let rs = write_and_build(&rproj, &rs_src, "rust");
    let exe = compile_rust_tests(&rs);
    let out = run_generated("rust", &rs, Some(&exe), &rproj);
    assert!(out.status.success(), "rust: {}", combined(&out));
    assert_eq!(
        fs::read_to_string(rout.join("hl_w.txt")).unwrap(),
        "OUTSIDE_ORIG"
    );
    assert_eq!(
        fs::read_to_string(rout.join("hl_a.txt")).unwrap(),
        "OUTSIDE_ORIG"
    );
    assert_eq!(
        fs::read_to_string(rproj.join("sandbox/hl_w.txt")).unwrap(),
        "PWNED"
    );
    assert_eq!(
        fs::read_to_string(rproj.join("sandbox/hl_a.txt")).unwrap(),
        if cfg!(windows) {
            "OUTSIDE_ORIGPWNED"
        } else {
            "OUTSIDE_ORIG"
        }
    );
}

#[cfg(windows)]
#[test]
fn v08_round6_d2_junction_sandbox_root_rejected_both_backends() {
    let base = workdir("d2");
    let proj = base.join("proj");
    let outside = base.join("outside");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "KEEP").unwrap();
    let mk = Command::new("cmd")
        .args(["/c", "mklink", "/J", "sandbox", outside.to_str().unwrap()])
        .current_dir(&proj)
        .output()
        .expect("mklink");
    assert!(mk.status.success(), "mklink failed: {}", combined(&mk));
    let src = r#"
(fn a_write () -> bool
  (cap fs_write) (pre true) (post true) (example => false)
  (write-file "new.txt" "PWNED"))
(fn b_append () -> bool
  (cap fs_write) (pre true) (post true) (example => false)
  (append-file "keep.txt" "X"))
(fn c_read () -> str
  (cap fs_read) (pre true) (post true) (example => "")
  (read-file "keep.txt"))
(fn d_exists () -> bool
  (cap fs_read) (pre true) (post true) (example => false)
  (file-exists "keep.txt"))
"#;
    let rs = write_and_build(&proj, src, "rust");
    let py = write_and_build(&proj, src, "python");
    let exe = compile_rust_tests(&rs);
    let rr = run_generated("rust", &rs, Some(&exe), &proj);
    assert!(rr.status.success(), "rust: {}", combined(&rr));
    let pr = run_generated("python", &py, None, &proj);
    assert!(pr.status.success(), "python: {}", combined(&pr));
    assert!(!outside.join("new.txt").exists());
    assert_eq!(
        fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "KEEP"
    );
    let listing: BTreeSet<String> = fs::read_dir(&outside)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        listing,
        BTreeSet::from(["keep.txt".to_string()]),
        "outside directory changed"
    );
    let _ = Command::new("cmd")
        .args(["/c", "rmdir", proj.join("sandbox").to_str().unwrap()])
        .output();
    let _ = fs::remove_dir_all(&base);
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn v08_round6_d3_undo_is_atomic_on_readonly_second_target() {
    let base = workdir("d3");
    let proj = base.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let src = "(fn f ((x i64)) -> i64 (cap none) (pre (>= x 0)) (post (>= result x)) (example (x 1) => 2) (+ x 1))\n";
    fs::write(proj.join("a.prism"), src).unwrap();
    let b1 = run_prism(&proj, &["build", "a.prism", "-o", "out.rs"]);
    assert!(b1.status.success(), "{}", combined(&b1));
    fs::write(proj.join("out.rs"), "EDIT_OUT").unwrap();
    fs::write(proj.join("out.rs.manifest.json"), "EDIT_MAN").unwrap();
    let b2 = run_prism(&proj, &["build", "a.prism", "-o", "out.rs"]);
    assert!(b2.status.success(), "{}", combined(&b2));
    fs::write(proj.join("out.rs"), "CURRENT_OUT").unwrap();
    fs::write(proj.join("out.rs.manifest.json"), "CURRENT_MAN").unwrap();
    let manifest = proj.join("out.rs.manifest.json");
    let mut perms = fs::metadata(&manifest).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&manifest, perms).unwrap();
    let undo = run_prism(&proj, &["undo"]);
    let undo_text = combined(&undo);
    let out_after = fs::read_to_string(proj.join("out.rs")).unwrap();
    let man_after = fs::read_to_string(&manifest).unwrap();
    let snapshot_left = proj.join(".prism_backup/run-00000002").is_dir();
    let mut perms = fs::metadata(&manifest).unwrap().permissions();
    perms.set_readonly(false);
    fs::set_permissions(&manifest, perms).unwrap();
    assert_eq!(undo.status.code(), Some(1), "{}", undo_text);
    assert!(undo_text.contains("E_UNDO"), "{}", undo_text);
    assert_eq!(out_after, "CURRENT_OUT", "partial restore: {}", undo_text);
    assert_eq!(man_after, "CURRENT_MAN", "partial restore: {}", undo_text);
    assert!(snapshot_left, "snapshot must remain for retry");
    let retry = run_prism(&proj, &["undo"]);
    assert!(retry.status.success(), "retry: {}", combined(&retry));
    assert_eq!(fs::read_to_string(proj.join("out.rs")).unwrap(), "EDIT_OUT");
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "EDIT_MAN");
}

#[test]
fn v08_round6_d4_deep_json_rejected_and_mcp_survives() {
    let deep = format!("{}0{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(mcp_json::parse(&deep).is_err());
    assert!(mcp_json::parse("[[[[[0]]]]]").is_ok());

    let base = workdir("d4");
    let sb = base.join("sb");
    fs::create_dir_all(&sb).unwrap();
    let mut input = Vec::new();
    input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":");
    input.extend(std::iter::repeat_n(b'[', 3000));
    input.extend(std::iter::repeat_n(b']', 3000));
    input.extend_from_slice(b"}\n{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"ping\"}\n");
    let (code, stdout, stderr) = mcp_raw(&sb, &input);
    assert_eq!(code, Some(0), "stderr: {}", stderr);
    assert!(!stderr.contains("overflowed its stack"), "{}", stderr);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 2, "stdout: {}", stdout);
    let first = mcp_json::parse(lines[0].trim()).expect("valid error JSON");
    assert_eq!(json_error_code(&first), Some("-32700"));
    let second = mcp_json::parse(lines[1].trim()).expect("valid ping JSON");
    assert_eq!(
        second.get("id").map(mcp_json::to_string),
        Some("99".to_string())
    );
    assert!(second.get("result").is_some());
}

#[cfg(windows)]
#[test]
fn v08_round6_d5_lone_surrogate_argv_is_usage_error_not_panic() {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let base = workdir("d5");
    let proj = base.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let src =
        "(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 1) => 2) (+ x 1))\n";
    fs::write(proj.join("a.prism"), src).unwrap();
    let wide: Vec<u16> = "bad"
        .encode_utf16()
        .chain(std::iter::once(0xD800))
        .chain(".rs".encode_utf16())
        .collect();
    let bad = OsString::from_wide(&wide);
    let out = Command::new(prism_bin())
        .current_dir(&proj)
        .args(["build", "a.prism", "-o"])
        .arg(&bad)
        .output()
        .expect("run prism");
    let text = combined(&out);
    assert_eq!(out.status.code(), Some(2), "{}", text);
    assert!(!text.contains("panicked"), "{}", text);
    assert!(text.contains("E_USAGE"), "{}", text);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed = mcp_json::parse(stdout.trim()).expect("valid E_USAGE JSON");
    assert!(parsed.get("errors").is_some());
    assert!(!proj.join("bad.rs").exists());

    let mcp = Command::new(mcp_bin()).arg(&bad).output().expect("run mcp");
    assert_eq!(mcp.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&mcp.stderr).contains("panicked"));
}

#[test]
fn v08_round6_d6_leading_zero_json_id_rejected_strictly() {
    for bad in [
        "{\"id\":01}",
        "{\"id\":-01}",
        "{\"id\":00}",
        "{\"id\":1.}",
        "{\"id\":1e}",
        "{\"id\":.5}",
        "{\"id\":+1}",
    ] {
        assert!(mcp_json::parse(bad).is_err(), "must reject {}", bad);
    }
    for good in [
        "{\"id\":0}",
        "{\"id\":-0}",
        "{\"id\":0.5}",
        "{\"id\":-0.5}",
        "{\"id\":1e2}",
        "{\"id\":1E+2}",
        "{\"id\":123}",
    ] {
        assert!(mcp_json::parse(good).is_ok(), "must accept {}", good);
    }

    let base = workdir("d6");
    let sb = base.join("sb");
    fs::create_dir_all(&sb).unwrap();
    let input = b"{\"jsonrpc\":\"2.0\",\"id\":01,\"method\":\"ping\"}\n\
{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
    let (code, stdout, stderr) = mcp_raw(&sb, input);
    assert_eq!(code, Some(0), "stderr: {}", stderr);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 2, "stdout: {}", stdout);
    let first = mcp_json::parse(lines[0].trim()).expect("response must be strict JSON");
    assert_eq!(json_error_code(&first), Some("-32700"));
    assert_eq!(
        first.get("id").map(mcp_json::to_string),
        Some("null".to_string())
    );
    let second = mcp_json::parse(lines[1].trim()).expect("ping response must be strict JSON");
    assert!(second.get("result").is_some());
}
