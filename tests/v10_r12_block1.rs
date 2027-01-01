//! Block 1 (audit r12) regression tests: generated-runtime filesystem
//! hardening (F-04/F-05/F-06, A5-02/A5-03) and parser fixes (A1-01/A1-02).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("prism_block1_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn prism(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run prism")
}

fn build(dir: &Path, src: &str, profile: Option<&str>, target: &str) -> PathBuf {
    fs::write(dir.join("prog.prism"), src).unwrap();
    let out_name = if target.starts_with("rust") {
        "out.rs"
    } else {
        "out.py"
    };
    let mut args: Vec<String> = vec!["build".into(), "prog.prism".into()];
    if let Some(profile) = profile {
        args.push("--profile".into());
        args.push(profile.into());
    }
    args.push("--target".into());
    args.push(target.into());
    args.push("-o".into());
    args.push(out_name.into());
    let out = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(&args)
        .current_dir(dir)
        .output()
        .expect("run prism build");
    assert!(
        out.status.success(),
        "build profile={profile:?} target={target} failed: {}",
        combined(&out)
    );
    dir.join(out_name)
}

fn python_cmd() -> (String, Vec<String>) {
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

fn run_generated(dir: &Path, generated: &Path, target: &str) -> Output {
    if target.starts_with("rust") {
        let exe = generated.with_extension("test.exe");
        let out = Command::new("rustc")
            .args(["--edition", "2021", "--test", "-D", "warnings"])
            .arg(generated)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("run rustc");
        assert!(out.status.success(), "rustc failed: {}", combined(&out));
        Command::new(&exe)
            .current_dir(dir)
            .output()
            .expect("run generated rust tests")
    } else {
        let (exe, args) = python_cmd();
        Command::new(exe)
            .args(&args)
            .arg(generated)
            .current_dir(dir)
            .output()
            .expect("run generated python")
    }
}

#[allow(unreachable_code)]
fn make_link(link: &Path, outside: &Path) -> bool {
    #[cfg(windows)]
    {
        let out = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .output()
            .expect("mklink");
        assert!(out.status.success(), "mklink failed: {}", combined(&out));
        return true;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside, link).unwrap();
        return true;
    }
    false
}

fn remove_link(link: &Path) {
    #[cfg(windows)]
    {
        if link.is_dir() {
            let _ = fs::remove_dir(link);
        } else {
            let _ = fs::remove_file(link);
        }
    }
    #[cfg(not(windows))]
    let _ = fs::remove_file(link);
}

/// File symlink to `outside_file`; on Windows without symlink privilege,
/// fall back to a junction to `outside_dir` as the destination link.
#[allow(unreachable_code)]
fn make_dest_link(link: &Path, outside_file: &Path, outside_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        let out = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                link.to_str().unwrap(),
                outside_file.to_str().unwrap(),
            ])
            .output()
            .expect("mklink file");
        if out.status.success() {
            return true;
        }
        return make_link(link, outside_dir);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside_file, link).unwrap();
        return true;
    }
    false
}

fn short_name(path: &Path) -> String {
    let script = format!(
        "$fso = New-Object -ComObject Scripting.FileSystemObject; $fso.GetFolder('{}').ShortPath",
        path.display()
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell short path");
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim().rsplit('\\').next().unwrap_or("").to_string()
}

const VALID: &str = "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) 1)";

#[test]
fn parser_nested_arr_and_trailing_bytes_are_bounded_errors() {
    let dir = temp_dir("parser");
    for depth in [129usize, 2000, 50000] {
        let ty = format!("{}u8{}", "(arr ".repeat(depth), " 1)".repeat(depth));
        let src = format!(
            "(fn f ((x {ty})) -> u32 (cap none) (pre true) (post true) (example (x (array 1)) => 1) 1)"
        );
        fs::write(dir.join("nested.prism"), src).unwrap();
        let out = prism(&dir, &["check", "nested.prism", "--profile", "v10"]);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(1), "depth {depth}: {text}");
        assert!(text.contains("E_ARRAY_NESTED"), "depth {depth}: {text}");
        assert!(text.len() < 8192, "depth {depth}: {} bytes", text.len());
    }
    for (ty, code) in [
        ("(arr)", "E_ARRAY_ELEM"),
        ("(arr (arr u8 2))", "E_ARRAY_NESTED"),
        ("(arr (bytes 8) 4)", "E_ARRAY_ELEM"),
    ] {
        let src = format!(
            "(fn f ((x {ty})) -> u32 (cap none) (pre true) (post true) (example (x (array 1)) => 1) 1)"
        );
        fs::write(dir.join("malformed.prism"), src).unwrap();
        let out = prism(&dir, &["check", "malformed.prism", "--profile", "v10"]);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(1), "{ty}: {text}");
        assert!(text.contains(code), "{ty} missing {code}: {text}");
        assert!(text.len() < 8192, "{ty}: {} bytes", text.len());
    }
    let cases = [
        format!("{VALID} b{}unterminated", '"'),
        format!("{VALID} b{}abc{}", '"', '\\'),
        format!("{VALID} b{}abc{}x4", '"', '\\'),
    ];
    for (i, src) in cases.iter().enumerate() {
        fs::write(dir.join("trailing.prism"), src).unwrap();
        let out = prism(&dir, &["check", "trailing.prism", "--profile", "v10"]);
        let text = combined(&out);
        assert_eq!(out.status.code(), Some(1), "case {i}: {text}");
        assert!(text.contains("E_LEX"), "case {i}: {text}");
    }
    fs::write(
        dir.join("ok.prism"),
        "(fn f () -> (bytes 8) (cap none) (pre true) (post true) (example => b\"a\") b\"a\")",
    )
    .unwrap();
    let out = prism(&dir, &["check", "ok.prism", "--profile", "v10"]);
    assert!(out.status.success(), "valid bytes: {}", combined(&out));
}

#[test]
fn generated_runtimes_are_hardened_and_v10_str_is_owned_cow() {
    let v10_src = r#"
(fn id_str ((s str)) -> str (cap none) (pre true) (post (== result s)) (example (s "x") => "x") s)
(fn loop_str () -> str (cap none) (pre true) (post true) (example => "a")
  (loop_bounded ((i u32) 0 2) ((acc str) "a") (max_steps 5) acc))
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" "hi"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => true) (append-file "notes/out.txt" "!"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "notes/missing.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "notes/missing.txt"))
"#;
    let legacy_src = r#"
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/out.txt" "hi"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => true) (append-file "notes/out.txt" "!"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "notes/missing.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "notes/missing.txt"))
"#;
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("codegen");
        let src = if profile.is_some() {
            v10_src
        } else {
            legacy_src
        };
        let generated = build(&dir, src, profile, target);
        let code = fs::read_to_string(&generated).unwrap();
        assert!(!code.contains("Box::leak"), "{profile:?}/{target} leaks");
        for needle in [".prism_backup", ".prism_mcp", "PRISM_MAX_TOTAL_WRITE_BYTES"] {
            assert!(
                code.contains(needle),
                "{profile:?}/{target} missing {needle}"
            );
        }
        if target == "rust" {
            assert!(
                code.contains("Cow<'static, str>"),
                "{profile:?} rust str type"
            );
            assert!(code.contains("prism_sandbox_protected"));
            assert!(code.contains("std::fs::rename"));
        } else {
            assert!(code.contains("__prism_protected_name"));
            assert!(code.contains("os.replace"));
            assert!(code.contains("st_nlink"));
        }
        if profile.is_some() {
            let out = run_generated(&dir, &generated, target);
            assert!(out.status.success(), "v10 {target} run: {}", combined(&out));
        }
    }
}

#[test]
fn junction_or_symlink_escape_rejected_all_runtimes() {
    let src = r#"
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "link/evil.txt" "PWNED"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file "link/secret.txt" "PWNED"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "link/secret.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "link/secret.txt"))
"#;
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("junction");
        let outside = dir.join("outside");
        let sandbox = dir.join("sandbox");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&sandbox).unwrap();
        fs::write(outside.join("secret.txt"), "SECRET").unwrap();
        if !make_link(&sandbox.join("link"), &outside) {
            return;
        }
        let generated = build(&dir, src, profile, target);
        let out = run_generated(&dir, &generated, target);
        remove_link(&sandbox.join("link"));
        assert!(
            out.status.success(),
            "{profile:?}/{target} junction run: {}",
            combined(&out)
        );
        assert!(
            !outside.join("evil.txt").exists(),
            "{profile:?}/{target} escaped"
        );
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "SECRET"
        );
    }
}

fn protected_src(target: &str) -> String {
    // Both backends atomically replace a hardlinked name on write.
    let hardlink_write = "true";
    // Append must reject hardlinks without copying outside content into the
    // sandbox. WAIVED RESIDUAL: Windows generated Rust has no safe std
    // hardlink-count API, so there append still succeeds (atomic rename
    // protects the outside target); Python and Unix Rust reject.
    let hardlink_append = if target == "python" || !cfg!(windows) {
        "false"
    } else {
        "true"
    };
    let alias = if cfg!(windows) {
        // 8.3 short-name aliases: every `~` form is rejected outright, so these
        // stay false whether or not the filesystem owns that exact short name.
        "(fn w_alias () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file \"CARGO~1.TOM\" \"PWNED\"))\n\
         (fn a_alias () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file \"CARGO~2.TOM\" \"PWNED\"))\n\
         (fn w_alias2 () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file \"CA8A3~1.TOM\" \"PWNED\"))\n\
         (fn r_alias () -> str (cap fs_read) (pre true) (post true) (example => \"\") (read-file \"CARGO~1.TOM\"))\n"
    } else {
        ""
    };
    // Same waived Windows-Rust residual for read/exists, encoded explicitly.
    let read_hardlink = if target == "python" || !cfg!(windows) {
        "(fn r_hardlink () -> str (cap fs_read) (pre true) (post true) (example => \"\") (read-file \"hl_r.txt\"))\n(fn e_hardlink () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists \"hl_r.txt\"))\n"
    } else {
        "(fn r_hardlink () -> str (cap fs_read) (pre true) (post true) (example => \"SECRET\") (read-file \"hl_r.txt\"))\n(fn e_hardlink () -> bool (cap fs_read) (pre true) (post true) (example => true) (file-exists \"hl_r.txt\"))\n"
    };
    format!(
        r#"
(fn w_env () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file ".env" "PWNED"))
(fn w_git () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file ".git/config" "PWNED"))
(fn w_backup () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file ".prism_backup/meta.txt" "PWNED"))
(fn w_mcp () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file ".prism_mcp/meta.txt" "PWNED"))
(fn w_pem () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "key.pem" "PWNED"))
(fn w_pkg_dir () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "package.json/evil.txt" "PWNED"))
(fn w_reserved () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "NUL.txt" "PWNED"))
(fn w_trailing () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "Cargo.toml." "PWNED"))
(fn w_dot_ssh () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file ".ssh./id_rsa" "PWNED"))
(fn r_env () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file ".env"))
(fn e_env () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists ".env"))
(fn w_normal () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "notes/ok.txt" "hi"))
(fn a_normal () -> bool (cap fs_write) (pre true) (post true) (example => true) (append-file "notes/app.txt" "B"))
(fn r_normal () -> str (cap fs_read) (pre true) (post true) (example => "hello") (read-file "notes/in.txt"))
(fn e_normal () -> bool (cap fs_read) (pre true) (post true) (example => true) (file-exists "notes/in.txt"))
(fn r_big () -> bool (cap fs_read) (pre true) (post true) (example => true) (== (read-file "big.txt") ""))
(fn w_hardlink () -> bool (cap fs_write) (pre true) (post true) (example => {hardlink_write}) (write-file "hl_w.txt" "PWNED"))
(fn a_hardlink () -> bool (cap fs_write) (pre true) (post true) (example => {hardlink_append}) (append-file "hl_a.txt" "PWNED"))
(fn a_hardlink_empty () -> bool (cap fs_write) (pre true) (post true) (example => {hardlink_append}) (append-file "hl_ae.txt" ""))
{alias}{read_hardlink}"#
    )
}

#[test]
fn protected_aliases_and_hardlinks_all_runtimes() {
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("protected");
        let sandbox = dir.join("sandbox");
        let outside = dir.join("outside");
        fs::create_dir_all(sandbox.join("notes")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(sandbox.join("Cargo.toml"), "SENTINEL").unwrap();
        fs::write(sandbox.join(".env"), "SECRET=1").unwrap();
        fs::write(sandbox.join("notes/in.txt"), "hello").unwrap();
        fs::write(sandbox.join("notes/app.txt"), "A").unwrap();
        fs::write(sandbox.join("big.txt"), vec![b'a'; 1_048_577]).unwrap();
        for name in ["hl_w.txt", "hl_a.txt", "hl_ae.txt", "hl_r.txt"] {
            fs::write(outside.join(name), "SECRET").unwrap();
            fs::hard_link(outside.join(name), sandbox.join(name)).unwrap();
        }
        let generated = build(&dir, &protected_src(target), profile, target);
        let out = run_generated(&dir, &generated, target);
        assert!(
            out.status.success(),
            "{profile:?}/{target} protected run: {}",
            combined(&out)
        );
        for name in ["hl_w.txt", "hl_a.txt", "hl_ae.txt", "hl_r.txt"] {
            assert_eq!(
                fs::read_to_string(outside.join(name)).unwrap(),
                "SECRET",
                "{profile:?}/{target} changed outside {name}"
            );
        }
        assert_eq!(
            fs::read_to_string(sandbox.join("Cargo.toml")).unwrap(),
            "SENTINEL"
        );
        assert_eq!(
            fs::read_to_string(sandbox.join(".env")).unwrap(),
            "SECRET=1"
        );
        assert_eq!(
            fs::read_to_string(sandbox.join("notes/app.txt")).unwrap(),
            "AB"
        );
        assert_eq!(
            fs::read_to_string(sandbox.join("notes/ok.txt")).unwrap(),
            "hi"
        );
        assert_eq!(
            fs::read_to_string(sandbox.join("hl_w.txt")).unwrap(),
            "PWNED",
            "{profile:?}/{target} hardlink write replaces the sandbox name"
        );
        // Append rejection must not copy outside content into the sandbox;
        // only the waived Windows-Rust residual still rewrites it.
        let expected_appended = if target == "rust" && cfg!(windows) {
            "SECRETPWNED"
        } else {
            "SECRET"
        };
        assert_eq!(
            fs::read_to_string(sandbox.join("hl_a.txt")).unwrap(),
            expected_appended,
            "{profile:?}/{target} append hardlink content"
        );
        assert_eq!(
            fs::read_to_string(sandbox.join("hl_ae.txt")).unwrap(),
            "SECRET",
            "{profile:?}/{target} empty append hardlink content"
        );
        for absent in [
            ".prism_backup",
            ".prism_mcp",
            ".ssh",
            "key.pem",
            "package.json",
        ] {
            assert!(
                !sandbox.join(absent).exists(),
                "{profile:?}/{target} created {absent}"
            );
        }
        for entry in fs::read_dir(&sandbox).unwrap().flatten() {
            assert!(
                !entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".prism_tmp_"),
                "temp file left behind: {:?}",
                entry.path()
            );
        }
    }
}

#[test]
fn v10_total_write_quota_rust_and_python() {
    let big = "a".repeat(1_048_576);
    let src = format!(
        r#"(fn big ((n u32)) -> str (cap none) (pre true) (post true) (example (n 0) => "") (if (== n 0) "" "{big}"))
(fn wa () -> bool (cap fs_write) (pre true) (post true) (example => true)
  (let ((o1 bool (write-file "big/a1.txt" (call big 1))) (o2 bool (write-file "big/a2.txt" (call big 1))) (o3 bool (write-file "big/a3.txt" (call big 1)))) (and o1 (and o2 o3))))
(fn wb () -> bool (cap fs_write) (pre true) (post true) (example => true)
  (let ((o1 bool (write-file "big/b1.txt" (call big 1))) (o2 bool (write-file "big/b2.txt" (call big 1))) (o3 bool (write-file "big/b3.txt" (call big 1)))) (and o1 (and o2 o3))))
"#
    );
    for target in ["rust", "python"] {
        let dir = temp_dir("quota");
        let generated = build(&dir, &src, Some("v10"), target);
        let out = run_generated(&dir, &generated, target);
        assert!(
            !out.status.success(),
            "v10 {target} quota must fail: {}",
            combined(&out)
        );
        let count = fs::read_dir(dir.join("sandbox/big"))
            .map(|entries| entries.flatten().count())
            .unwrap_or(0);
        assert_eq!(count, 5, "v10 {target} quota file count");
    }
}

#[test]
fn sandbox_root_link_rejected_all_runtimes() {
    let src = r#"
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "evil.txt" "PWNED"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file "secret.txt" "PWNED"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "secret.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "secret.txt"))
"#;
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("rootlink");
        let outside = dir.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "SECRET").unwrap();
        if !make_link(&dir.join("sandbox"), &outside) {
            return;
        }
        let generated = build(&dir, src, profile, target);
        let out = run_generated(&dir, &generated, target);
        remove_link(&dir.join("sandbox"));
        assert!(
            out.status.success(),
            "{profile:?}/{target} sandbox-root link run: {}",
            combined(&out)
        );
        assert!(
            !outside.join("evil.txt").exists(),
            "{profile:?}/{target} escaped"
        );
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "SECRET"
        );
    }
}

#[test]
fn destination_link_rejected_all_runtimes() {
    let src = r#"
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "dest.txt" "PWNED"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file "dest.txt" "PWNED"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "dest.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "dest.txt"))
(fn w_ok () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file "ok.txt" "hi"))
"#;
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("destlink");
        let outside = dir.join("outside");
        let sandbox = dir.join("sandbox");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&sandbox).unwrap();
        fs::write(outside.join("secret.txt"), "SECRET").unwrap();
        if !make_dest_link(
            &sandbox.join("dest.txt"),
            &outside.join("secret.txt"),
            &outside,
        ) {
            return;
        }
        let generated = build(&dir, src, profile, target);
        let out = run_generated(&dir, &generated, target);
        remove_link(&sandbox.join("dest.txt"));
        assert!(
            out.status.success(),
            "{profile:?}/{target} destination link run: {}",
            combined(&out)
        );
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "SECRET"
        );
        assert_eq!(fs::read_to_string(sandbox.join("ok.txt")).unwrap(), "hi");
    }
}

#[test]
fn protected_directory_via_8_3_alias_rejected_all_runtimes() {
    if !cfg!(windows) {
        return;
    }
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (None, "rust"),
        (None, "python"),
    ] {
        let dir = temp_dir("aliasdir");
        let protected = dir.join("sandbox/.prism_backup");
        fs::create_dir_all(&protected).unwrap();
        fs::write(protected.join("secret.txt"), "SENTINEL").unwrap();
        let short = short_name(&protected);
        if !short.contains('~') {
            continue;
        }
        let src = format!(
            r#"
(fn w () -> bool (cap fs_write) (pre true) (post true) (example => false) (write-file "{short}/evil.txt" "PWNED"))
(fn a () -> bool (cap fs_write) (pre true) (post true) (example => false) (append-file "{short}/secret.txt" "PWNED"))
(fn r () -> str (cap fs_read) (pre true) (post true) (example => "") (read-file "{short}/secret.txt"))
(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists "{short}/secret.txt"))
"#
        );
        let generated = build(&dir, &src, profile, target);
        let out = run_generated(&dir, &generated, target);
        assert!(
            out.status.success(),
            "{profile:?}/{target} 8.3 protected-dir alias {short} run: {}",
            combined(&out)
        );
        assert!(
            !protected.join("evil.txt").exists(),
            "{profile:?}/{target} alias escaped"
        );
        assert_eq!(
            fs::read_to_string(protected.join("secret.txt")).unwrap(),
            "SENTINEL"
        );
    }
}

#[test]
fn append_quota_empty_and_small_appends() {
    let big = "a".repeat(1_048_576);
    let src = format!(
        r#"(fn big ((n u32)) -> str (cap none) (pre true) (post true) (example (n 0) => "") (if (== n 0) "" "{big}"))
(fn q () -> bool (cap fs_write) (pre true) (post true) (example => true)
  (let ((o1 bool (write-file "big/a1.txt" (call big 1))) (o2 bool (write-file "big/a2.txt" (call big 1))) (o3 bool (write-file "big/a3.txt" (call big 1))) (o4 bool (write-file "big/a4.txt" (call big 1))) (e1 bool (append-file "big/a1.txt" "")) (e2 bool (append-file "big/a1.txt" "")) (e3 bool (append-file "empty.txt" "")) (a1 bool (append-file "seed.txt" "x")) (e4 bool (append-file "seed.txt" "")) (o5 bool (write-file "z.txt" "z")) (a2 bool (append-file "empty.txt" "y")))
    (and o1 (and o2 (and o3 (and o4 (and e1 (and e2 (and e3 (and a1 (and e4 (and (== o5 false) (== a2 false)))))))))))))
"#
    );
    for target in ["rust", "python"] {
        let dir = temp_dir("appendquota");
        let sandbox = dir.join("sandbox");
        fs::create_dir_all(&sandbox).unwrap();
        fs::write(sandbox.join("seed.txt"), vec![b'a'; 1_048_575]).unwrap();
        let generated = build(&dir, &src, Some("v10"), target);
        let out = run_generated(&dir, &generated, target);
        assert!(
            out.status.success(),
            "v10 {target} empty/small append quota run: {}",
            combined(&out)
        );
        let seed = fs::read(sandbox.join("seed.txt")).unwrap();
        assert_eq!(seed.len(), 1_048_576, "v10 {target} seed length");
        assert_eq!(seed[seed.len() - 1], b'x');
        assert_eq!(fs::metadata(sandbox.join("empty.txt")).unwrap().len(), 0);
        assert_eq!(
            fs::metadata(sandbox.join("big/a1.txt")).unwrap().len(),
            1_048_576
        );
        assert!(
            !sandbox.join("z.txt").exists(),
            "v10 {target} quota exceeded"
        );
    }
}

#[test]
fn v10_call_depth_boundary_is_exactly_64_frames() {
    fn chain(len: usize) -> String {
        let mut src = String::new();
        for i in 0..len {
            let body = if i + 1 == len {
                "x".to_string()
            } else {
                format!("(call step{} x)", i + 1)
            };
            src.push_str(&format!(
                "(fn step{} ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) {})\n",
                i, body
            ));
        }
        src
    }
    for (profile, target) in [
        (Some("v10"), "rust"),
        (Some("v10"), "python"),
        (Some("sw-gb"), "rust-nostd"),
    ] {
        for (len, expect_ok) in [(64usize, true), (65usize, false)] {
            let dir = temp_dir("depthbound");
            let generated = build(&dir, &chain(len), profile, target);
            let out = run_generated(&dir, &generated, target);
            let text = combined(&out);
            assert_eq!(
                out.status.success(),
                expect_ok,
                "{profile:?}/{target} chain len {len}: {text}"
            );
            if !expect_ok {
                assert!(
                    text.contains("call depth exceeded") || text.contains("DepthExceeded"),
                    "{profile:?}/{target} chain len {len} missing depth error: {text}"
                );
            }
        }
    }
}

#[test]
fn fs_helper_emission_is_usage_based_and_visibility_scoped() {
    let cases = [
        ("(fn r () -> str (cap fs_read) (pre true) (post true) (example => \"\") (read-file \"a.txt\"))", "prism_read_file"),
        ("(fn w () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file \"a.txt\" \"hi\"))", "prism_write_file"),
        ("(fn a () -> bool (cap fs_write) (pre true) (post true) (example => true) (append-file \"a.txt\" \"hi\"))", "prism_append_file"),
        ("(fn e () -> bool (cap fs_read) (pre true) (post true) (example => false) (file-exists \"a.txt\"))", "prism_file_exists"),
    ];
    for (src, helper) in cases {
        let dir = temp_dir("fsusage");
        let generated = build(&dir, src, Some("v10"), "rust");
        let code = fs::read_to_string(&generated).unwrap();
        assert!(
            code.contains(&format!("pub fn {helper}")),
            "v10 missing pub {helper}"
        );
        for other in [
            "prism_read_file",
            "prism_write_file",
            "prism_append_file",
            "prism_file_exists",
        ] {
            if other != helper {
                assert!(
                    !code.contains(other),
                    "v10 {helper}-only module emitted {other}"
                );
            }
        }
        let out = run_generated(&dir, &generated, "rust");
        assert!(
            out.status.success(),
            "v10 {helper}-only run: {}",
            combined(&out)
        );
    }
    let dir = temp_dir("fspure");
    let generated = build(&dir, VALID, Some("v10"), "rust");
    let code = fs::read_to_string(&generated).unwrap();
    for needle in [
        "prism_read_file",
        "prism_write_file",
        "prism_append_file",
        "prism_file_exists",
        "PRISM_MAX_FILE_BYTES",
        "prism_sandbox_path",
    ] {
        assert!(!code.contains(needle), "pure v10 module emitted {needle}");
    }
    let out = run_generated(&dir, &generated, "rust");
    assert!(out.status.success(), "pure v10 run: {}", combined(&out));
    let dir = temp_dir("fslegacy");
    let generated = build(&dir, cases[0].0, None, "rust");
    let code = fs::read_to_string(&generated).unwrap();
    assert!(
        code.contains("\nfn prism_read_file"),
        "legacy helper present"
    );
    assert!(
        !code.contains("pub fn prism_"),
        "legacy helpers stay private"
    );
    let out = run_generated(&dir, &generated, "rust");
    assert!(
        out.status.success(),
        "legacy read-only run: {}",
        combined(&out)
    );
}
