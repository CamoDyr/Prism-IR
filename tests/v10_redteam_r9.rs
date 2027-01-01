use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::mcp_json::{obj, s, to_string, Json};
use prism::v10::check::check_source;
use prism::v10::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn tmp(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("prism_r9_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn codes(profile: Profile, src: &str, lib: Option<&Path>) -> Vec<String> {
    check_source(profile, src, lib)
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

fn has(profile: Profile, src: &str, lib: Option<&Path>, code: &str) -> bool {
    codes(profile, src, lib).iter().any(|c| c == code)
}

fn prism_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn run(cmd: &[&str], cwd: &Path) -> Output {
    Command::new(cmd[0])
        .args(&cmd[1..])
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run {:?}: {}", cmd, e))
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{} failed: {:?}\nstdout={}\nstderr={}",
        label,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn fn_bool(name: &str, body: &str) -> String {
    format!(
        "(fn {name} ((mode u32)) -> bool\n  (cap fs_write) (pre true) (post true)\n  (example (mode 1) => true) (example (mode 2) => true)\n  {body})\n"
    )
}

#[test]
fn r9_stack_budget_blocks_chains_temporaries_and_1024_arrays() {
    let chain = r#"
(fn callee ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 40000) b"OK")) x))
(fn caller ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 40000) b"OK")) (call callee x)))
"#;
    assert!(has(Profile::SwGb, chain, None, "E_STACK_BUDGET"));
    let mut expr = "a".to_string();
    for _ in 0..8 {
        expr = format!("(map dbl {})", expr);
    }
    let maps = format!(
        "(fn dbl ((x u64)) -> u64\n  (cap none) (pre true) (post true)\n  (example (x 0) => 0) (example (x 1) => 2)\n  (+ x x))\n(fn blast ((a (arr u64 1024))) -> (arr u64 1024)\n  (cap none) (pre true) (post true)\n  (example (a (array-cap 1024)) => (array-cap 1024))\n  {})\n",
        expr
    );
    let codes_maps = codes(Profile::SwGb, &maps, None);
    assert!(
        codes_maps.iter().any(|c| c == "E_STACK_BUDGET"),
        "{:?}",
        codes_maps
    );
    let lets = r#"
(fn many ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((a1 (arr u64 1024) (array-cap 1024))
        (a2 (arr u64 1024) (array-cap 1024))
        (a3 (arr u64 1024) (array-cap 1024))
        (a4 (arr u64 1024) (array-cap 1024))
        (a5 (arr u64 1024) (array-cap 1024))
        (a6 (arr u64 1024) (array-cap 1024))
        (a7 (arr u64 1024) (array-cap 1024))
        (a8 (arr u64 1024) (array-cap 1024)))
    x))
"#;
    assert!(has(Profile::SwGb, lets, None, "E_STACK_BUDGET"));
}

#[test]
fn r9_taint_containers_cannot_launder_into_writes() {
    let set_get = fn_bool(
        "t_set_get",
        r#"(let ((b bool (== (read-file "notes/in.txt") "go"))
                 (a (arr bool 4) (array-cap 4 b false)))
             (let ((a2 (arr bool 4) (set-or a 1 true)))
               (if (get-or a2 0 false)
                 (let ((w bool (write-file "reports/out.txt" "x"))) true)
                 true)))"#,
    );
    assert!(has(Profile::V10, &set_get, None, "E_TAINT_IMPLICIT"));
    let len_arr = fn_bool(
        "t_len",
        r#"(let ((b bool (== (read-file "notes/in.txt") "go"))
                 (a (arr bool 4) (array-cap 4 b false)))
             (if (== (len a) 4)
               (let ((w bool (write-file "reports/out.txt" "x"))) true)
               true))"#,
    );
    assert!(has(Profile::V10, &len_arr, None, "E_TAINT_IMPLICIT"));
    let bytes_len = fn_bool(
        "t_bytes",
        r#"(let ((b (bytes 2) (if (== (read-file "notes/in.txt") "go") b"AB" b"CD")))
             (if (== (bytes-len b) 2)
               (let ((w bool (write-file "reports/out.txt" "x"))) true)
               true))"#,
    );
    assert!(has(Profile::V10, &bytes_len, None, "E_TAINT_IMPLICIT"));
    let fold_src = r#"
(fn bor ((acc bool) (x bool)) -> bool
  (cap none) (pre true) (post true)
  (example (acc false) (x false) => false)
  (example (acc false) (x true) => true)
  (or acc x))
(fn t_fold ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((b bool (== (read-file "notes/in.txt") "go"))
        (a (arr bool 4) (array-cap 4 b false)))
    (if (fold bor false a)
      (let ((w bool (write-file "reports/out.txt" "x"))) true)
      true)))
"#;
    assert!(has(Profile::V10, fold_src, None, "E_TAINT_IMPLICIT"));
    let path = fn_bool(
        "t_path",
        r#"(let ((w bool (write-file (read-file "notes/in.txt") "x"))) true)"#,
    );
    assert!(has(Profile::V10, &path, None, "E_TAINT_PATH"));
    let path_if = fn_bool(
        "t_path_if",
        r#"(let ((w bool (write-file (if (== (read-file "notes/in.txt") "go") "reports/a.txt" "reports/b.txt") "x"))) true)"#,
    );
    assert!(has(Profile::V10, &path_if, None, "E_TAINT_PATH"));
}

#[test]
fn r9_imported_library_checked_by_r27_r28() {
    let dir = tmp("badlib");
    fs::write(
        dir.join("badlib.prism"),
        r#"(lib badlib (export no_contract str_fn big fs_fn))
(fn no_contract ((x u32)) -> u32
  (cap none)
  (example (x 1) => 1) (example (x 2) => 2) x)
(fn str_fn ((s str)) -> u32
  (cap none) (pre true) (post true)
  (example (s "a") => 1) (example (s "b") => 2) 1)
(fn big ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((b (bytes 1048576) b"OK")) x))
(fn fs_fn ((x u32)) -> u32
  (cap fs_read) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
"#,
    )
    .unwrap();
    let main = r#"
(use "badlib" (no_contract) (str_fn) (big) (fs_fn))
(fn main_fn ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
"#;
    let c = codes(Profile::SwGb, main, Some(&dir));
    for code in [
        "E_SW_GB_CONTRACT",
        "E_SW_GB_TYPE",
        "E_STACK_BUDGET",
        "E_SW_GB_CAP",
    ] {
        assert!(c.iter().any(|x| x == code), "missing {} in {:?}", code, c);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r9_sw_gb_casts_overflow_and_divzero_no_panic() {
    let dir = tmp("runtime");
    let src = r#"
(fn f64_u8 ((x f64)) -> u8
  (cap none) (pre true) (post true)
  (example (x 0.0) => 0) (example (x 255.9) => 255) (to-u8 x))
(fn f64_i32 ((x f64)) -> i32
  (cap none) (pre true) (post true)
  (example (x 0.0) => 0) (example (x -1.0) => -1) (to-i32 x))
(fn div_u32 ((a u32) (b u32)) -> u32
  (cap none) (pre true) (post true)
  (example (a 4) (b 2) => 2) (example (a 9) (b 3) => 3) (/ a b))
(fn add_u8 ((a u8) (b u8)) -> u8
  (cap none) (pre true) (post true)
  (example (a 1) (b 2) => 3) (example (a 200) (b 55) => 255) (+ a b))
(fn sub_i32 ((a i32) (b i32)) -> i32
  (cap none) (pre true) (post true)
  (example (a 5) (b 2) => 3) (example (a -5) (b -2) => -3) (- a b))
"#;
    fs::write(dir.join("m.prism"), src).unwrap();
    let build = run(
        &[
            prism_bin().to_str().unwrap(),
            "build",
            "m.prism",
            "--profile",
            "sw-gb",
            "--target",
            "rust-nostd",
            "-o",
            "out.rs",
        ],
        &dir,
    );
    assert_ok(&build, "build sw-gb runtime audit");
    let code = fs::read_to_string(dir.join("out.rs")).unwrap();
    assert!(code.starts_with("#![no_std]\n#![forbid(unsafe_code)]\n"));
    for bad in [
        "extern crate alloc",
        "Vec<",
        "String",
        "Box",
        "Cow<'",
        "panic!",
        ".unwrap(",
        ".expect(",
        "unsafe {",
        " as u",
        " as i",
        "f64 as",
    ] {
        assert!(!code.contains(bad), "forbidden token {bad:?}");
    }
    let lib = run(
        &[
            "rustc",
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--crate-name",
            "generated",
            "-D",
            "warnings",
            "out.rs",
            "-o",
            "libgenerated.rlib",
        ],
        &dir,
    );
    assert_ok(&lib, "rustc sw-gb no_std lib");
    let harness = r#"
extern crate generated;
use generated::*;
#[test]
fn attacks() {
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 256.0, -256.0] {
        assert_eq!(f64_u8(x), Err(PrismError::Overflow));
    }
    assert_eq!(f64_u8(-0.9), Ok(0));
    assert_eq!(f64_u8(255.9), Ok(255));
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2147483648.0, -2147483649.0] {
        assert_eq!(f64_i32(x), Err(PrismError::Overflow));
    }
    assert_eq!(f64_i32(-1.0), Ok(-1));
    assert_eq!(f64_i32(256.0), Ok(256));
    assert_eq!(div_u32(10, 0), Err(PrismError::DivisionByZero));
    assert_eq!(add_u8(255, 1), Err(PrismError::Overflow));
    assert_eq!(add_u8(200, 55), Ok(255));
    assert_eq!(sub_i32(i32::MIN, 1), Err(PrismError::Overflow));
    assert_eq!(sub_i32(i32::MAX, -1), Err(PrismError::Overflow));
}
"#;
    fs::write(dir.join("harness.rs"), harness).unwrap();
    let h = run(
        &[
            "rustc",
            "--edition",
            "2021",
            "--test",
            "-D",
            "warnings",
            "harness.rs",
            "--extern",
            "generated=libgenerated.rlib",
            "-L",
            ".",
            "-o",
            "harness.exe",
        ],
        &dir,
    );
    assert_ok(&h, "rustc redteam harness");
    let exe = dir.join("harness.exe");
    let rr = run(&[exe.to_str().unwrap()], &dir);
    assert_ok(&rr, "redteam harness run");
    assert!(String::from_utf8_lossy(&rr.stdout).contains("test result: ok."));
    let _ = fs::remove_dir_all(&dir);
}

fn mcp_req(
    stdin: &mut std::process::ChildStdin,
    reader: &mut BufReader<std::process::ChildStdout>,
    id: i64,
    method: &str,
    params: Option<Json>,
) -> Json {
    let mut fields = vec![
        ("jsonrpc", s("2.0")),
        ("id", prism::mcp_json::n(id)),
        ("method", s(method)),
    ];
    if let Some(p) = params {
        fields.push(("params", p));
    }
    let msg = to_string(&obj(fields));
    writeln!(stdin, "{}", msg).unwrap();
    stdin.flush().unwrap();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        if n == 0 {
            panic!("prism-mcp closed stdout");
        }
        if let Ok(v) = prism::mcp_json::parse(line.trim()) {
            if matches!(v.get("id"), Some(Json::Num(x)) if x == &id.to_string()) {
                return v;
            }
        }
    }
}

#[test]
fn r9_prism_mcp_accepts_profile_in_run_and_shell() {
    let mcp = PathBuf::from(option_env!("CARGO_BIN_EXE_prism-mcp").unwrap_or(""));
    let mcp = if mcp.as_os_str().is_empty() {
        PathBuf::from("target")
            .join("debug")
            .join(if cfg!(windows) {
                "prism-mcp.exe"
            } else {
                "prism-mcp"
            })
    } else {
        mcp
    };
    let dir = tmp("mcp");
    let ws = dir.join("ws");
    fs::create_dir_all(&ws).unwrap();
    let mut child = Command::new(&mcp)
        .args(["--sandbox", ws.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let init = mcp_req(
        &mut stdin,
        &mut reader,
        1,
        "initialize",
        Some(obj(vec![("protocolVersion", s("2025-06-18"))])),
    );
    assert!(to_string(&init).contains("prism-mcp"));
    writeln!(
        stdin,
        "{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}}"
    )
    .unwrap();
    stdin.flush().unwrap();
    let list = mcp_req(&mut stdin, &mut reader, 2, "tools/list", Some(obj(vec![])));
    let list_text = to_string(&list);
    assert!(list_text.contains("prism_run"));
    assert!(list_text.contains("prism_shell_step"));
    assert!(list_text.contains("profile"));
    assert!(list_text.contains("v10"));
    assert!(list_text.contains("sw-gb"));
    let code = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (example (x 2) => 3) (+ x 1))";
    let run_params = obj(vec![
        ("code", s(code)),
        ("target", s("rust")),
        ("profile", s("v10")),
    ]);
    let run_resp = mcp_req(
        &mut stdin,
        &mut reader,
        3,
        "tools/call",
        Some(obj(vec![
            ("name", s("prism_run")),
            ("arguments", run_params),
        ])),
    );
    let run_text = to_string(&run_resp);
    assert!(!run_text.contains("\"isError\":true"), "{}", run_text);
    assert!(run_text.contains("ok"), "{}", run_text);
    let shell_step = format!("(step (run-ir \"{}\"))", code.replace('"', "\\\""));
    let shell_params = obj(vec![("step", s(&shell_step)), ("profile", s("v10"))]);
    let shell_resp = mcp_req(
        &mut stdin,
        &mut reader,
        4,
        "tools/call",
        Some(obj(vec![
            ("name", s("prism_shell_step")),
            ("arguments", shell_params),
        ])),
    );
    let shell_text = to_string(&shell_resp);
    assert!(!shell_text.contains("\"isError\":true"), "{}", shell_text);
    assert!(shell_text.contains("ok"), "{}", shell_text);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
}
