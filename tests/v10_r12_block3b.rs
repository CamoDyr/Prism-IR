//! Direct tests for snapshot registry, rule status, manifest schema, contracts,
//! v09 runtime-name collisions, and executed Python `ret` positions.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use prism::diagnostics::DiagMode;
use prism::v10::check::{check_source, explain_source_with_target};
use prism::v10::profile::Profile;

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("prism-block3b-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn prism(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), text)
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{:02x}", b)).collect()
}

fn field<'a>(text: &'a str, name: &str) -> &'a str {
    let marker = format!("\"{}\":\"", name);
    let start = text.find(&marker).unwrap() + marker.len();
    let end = text[start..].find('"').unwrap() + start;
    &text[start..end]
}

#[test]
fn forged_duplicate_and_hardlinked_snapshots_are_rejected() {
    let dir = temp_dir("forged");
    fs::write(dir.join("out.txt"), "current").unwrap();
    let run = dir.join(".prism_backup").join("run-00000001");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("file-0"), "old").unwrap();
    fs::write(run.join("meta.txt"), format!("1\t0\t{}\n", hex("out.txt"))).unwrap();
    assert!(prism::backup::undo_last_in(&dir).is_err());
    assert_eq!(fs::read_to_string(dir.join("out.txt")).unwrap(), "current");
    assert!(run.exists(), "rejected snapshot must be retained");

    let dir = temp_dir("duplicate-snapshot");
    fs::write(dir.join("out.txt"), "current").unwrap();
    let run = dir.join(".prism_backup").join("run-00000001");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("file-0"), "old").unwrap();
    fs::write(run.join("file-1"), "older").unwrap();
    fs::write(
        run.join("meta.txt"),
        format!("1\t0\t{0}\n1\t1\t{0}\n", hex("out.txt")),
    )
    .unwrap();
    assert!(prism::backup::undo_last_in(&dir).is_err());
    assert_eq!(fs::read_to_string(dir.join("out.txt")).unwrap(), "current");

    // Even with a correctly computed registry digest, a hardlinked payload
    // is rejected and neither target nor victim changes.
    let dir = temp_dir("hardlink-snapshot");
    fs::write(dir.join("out.txt"), "current").unwrap();
    fs::write(dir.join("victim.txt"), "victim").unwrap();
    let backup = dir.join(".prism_backup");
    let run = backup.join("run-00000001");
    fs::create_dir_all(&run).unwrap();
    fs::hard_link(dir.join("victim.txt"), run.join("file-0")).unwrap();
    let meta = format!("1\t0\t{}\n", hex("out.txt"));
    fs::write(run.join("meta.txt"), &meta).unwrap();
    let mut data = meta.into_bytes();
    data.push(0);
    data.extend_from_slice(b"file-0");
    data.push(0);
    data.extend_from_slice(b"victim");
    fs::write(
        backup.join("registry.txt"),
        format!("run-00000001\t{}\n", prism::sha256::sha256_hex(&data)),
    )
    .unwrap();
    assert!(prism::backup::undo_last_in(&dir).is_err());
    assert_eq!(fs::read_to_string(dir.join("out.txt")).unwrap(), "current");
    assert_eq!(
        fs::read_to_string(dir.join("victim.txt")).unwrap(),
        "victim"
    );
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn registered_snapshot_cleanup_failure_retains_and_rolls_back() {
    let dir = temp_dir("registered-undo");
    let main = dir.join("main.prism");
    fs::write(
        &main,
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)\n",
    )
    .unwrap();
    let out = dir.join("out.rs");
    let (code, stdout) = prism(&[
        "--sandbox",
        dir.to_str().unwrap(),
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(0), "{}", stdout);
    let run = dir.join(".prism_backup").join("run-00000001");
    assert!(run.join("meta.txt").exists());
    assert!(dir.join(".prism_backup").join("registry.txt").exists());
    fs::write(&out, "changed").unwrap();
    let meta = run.join("meta.txt");
    let mut perms = fs::metadata(&meta).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&meta, perms).unwrap();
    let (code, stdout) = prism(&["--sandbox", dir.to_str().unwrap(), "undo"]);
    assert_ne!(code, Some(0), "{}", stdout);
    assert_eq!(fs::read_to_string(&out).unwrap(), "changed");
    assert!(run.exists(), "cleanup failure must retain the snapshot");
    let mut perms = fs::metadata(&meta).unwrap().permissions();
    perms.set_readonly(false);
    fs::set_permissions(&meta, perms).unwrap();
    let (code, stdout) = prism(&["--sandbox", dir.to_str().unwrap(), "undo"]);
    assert_eq!(code, Some(0), "{}", stdout);
    assert!(!out.exists());
    assert!(!dir.join("out.rs.manifest.json").exists());
}

#[test]
fn rule_status_and_manifest_schema_across_profiles_and_targets() {
    let src = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)";
    let v09 = prism::explain::explain_source_with_mode(src, None, DiagMode::Full);
    assert!(v09.ok);
    assert_eq!(v09.rules.len(), 22);
    assert_eq!(v09.rules.first().unwrap().id, "R01");
    assert_eq!(v09.rules.last().unwrap().id, "R22");
    for (profile, target) in [
        (Profile::V10, "rust"),
        (Profile::V10, "python"),
        (Profile::parse("sw-gb").unwrap(), "rust-nostd"),
    ] {
        let report = explain_source_with_target(profile, src, None, target);
        assert!(report.ok, "{:?}", report.diagnostics);
        assert_eq!(report.rules.len(), 28);
        let status = |id: &str| report.rules.iter().find(|r| r.id == id).unwrap().status;
        assert_eq!(status("R18"), "not_evaluated");
        assert_eq!(status("R21"), "not_evaluated");
        assert_eq!(status("R20"), "pass");
        if target == "python" {
            assert_eq!(status("R17"), "not_evaluated");
            assert!(report.rust_sha256.is_empty());
            assert_eq!(report.code_sha256.len(), 64);
            assert_eq!(status("R28"), "not_evaluated");
        } else {
            assert_eq!(status("R17"), "pass");
            assert_eq!(report.rust_sha256, report.code_sha256);
        }
        if target == "rust-nostd" {
            assert_eq!(status("R28"), "pass");
        }
    }
    let checked = check_source(Profile::V10, src, None);
    let status = |id: &str| checked.rules.iter().find(|r| r.id == id).unwrap().status;
    assert_eq!(status("R17"), "not_evaluated");
    assert_eq!(status("R19"), "not_evaluated");
    assert_eq!(status("R20"), "not_evaluated");

    let dir = temp_dir("manifest-schema");
    let main = dir.join("main.prism");
    fs::write(&main, src).unwrap();
    for (target, out_name) in [("python", "out.py"), ("rust", "out.rs")] {
        let out = dir.join(out_name);
        let (code, stdout) = prism(&[
            "build",
            main.to_str().unwrap(),
            "--profile",
            "v10",
            "--target",
            target,
            "-o",
            out.to_str().unwrap(),
            "--force",
        ]);
        assert_eq!(code, Some(0), "{}", stdout);
        let manifest = fs::read_to_string(dir.join(format!("{}.manifest.json", out_name))).unwrap();
        assert!(manifest.contains("\"schema_version\":\"1.1\""));
        assert!(manifest.contains(&format!("\"target\":\"{}\"", target)));
        assert_eq!(field(&manifest, "code_sha256").len(), 64);
        if target == "python" {
            assert!(!manifest.contains("\"rust_sha256\""));
        } else {
            assert_eq!(
                field(&manifest, "rust_sha256"),
                field(&manifest, "code_sha256")
            );
        }
    }
}

#[test]
fn contracts_reject_filter_fold_and_v09_runtime_collisions() {
    let head = r#"
(fn is-pos ((x u32)) -> bool (cap none) (pre true) (post true)
  (example (x 1) => true) (example (x 0) => false) (> x 0))
(fn add ((acc u32) (x u32)) -> u32 (cap none) (pre true) (post true)
  (example (acc 0) (x 1) => 1) (example (acc 2) (x 3) => 5) (+ acc x))
"#;
    for pre in ["(== (len (filter is-pos a)) 0)", "(== (fold add 0 a) 0)"] {
        let src = format!(
            "{}(fn f ((a (arr u32 4))) -> u32 (cap none) (pre {}) (post true) (example (a (array-cap 4 1 2)) => 2) (len a))",
            head, pre
        );
        for profile in [Profile::V10, Profile::parse("sw-gb").unwrap()] {
            let checked = check_source(profile, &src, None);
            assert!(
                checked.diagnostics.iter().any(|d| {
                    d.code.starts_with("E_CONTRACT")
                        || d.code == "E_CALL_IN_CONTRACT"
                        || d.code == "E_TYPE"
                }),
                "{} {:?}",
                pre,
                checked.diagnostics
            );
        }
    }
    let v09_cases = [
        "(fn fuel ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)",
        "(fn f ((fuel u32)) -> u32 (cap none) (pre true) (post true) (example (fuel 1) => 1) fuel)",
        "(lib foo (export fuel)) (fn fuel ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) x)",
        "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (let ((fuel u32 x)) fuel))",
    ];
    for src in v09_cases {
        assert!(prism::compile_source(src).is_err(), "{}", src);
    }
    let dir = temp_dir("v09-alias");
    let lib = dir.join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::write(
        lib.join("lib1.prism"),
        "(lib lib1 (export inc))\n(fn inc ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (example (x 2) => 3) (+ x 1))\n",
    )
    .unwrap();
    let src = "(use \"lib1\" (inc as fuel)) (fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 2) (call fuel x))";
    assert!(prism::compile_source_with_lib_dir(src, &lib).is_err());
}

#[test]
fn v10_hostile_runtime_names_compile_and_run() {
    let dir = temp_dir("hostile-rust");
    let main = dir.join("main.prism");
    fs::write(
        &main,
        r#"
(fn prism_charge ((fuel u32) (prism_panic u32)) -> u32 (cap none) (pre true) (post true)
  (example (fuel 1) (prism_panic 2) => 3) (example (fuel 2) (prism_panic 3) => 5)
  (let ((prism_charge u32 (+ fuel prism_panic))) prism_charge))
(fn PrismError ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (let ((PRISM_X u32 x)) (+ PRISM_X 1)))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 4) (example (x 2) => 7)
  (+ (call prism_charge x x) (call PrismError x)))
"#,
    )
    .unwrap();
    let out = dir.join("out.rs");
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "-o",
        out.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(code, Some(0), "{}", stdout);
    let exe = dir.join("out_tests.exe");
    let compile = Command::new("rustc")
        .args(["--edition", "2021", "--test", "-D", "warnings"])
        .arg(&out)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&exe).arg("--test-threads=1").output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
}

#[test]
fn python_ret_positions_execute() {
    let dir = temp_dir("python-ret");
    let main = dir.join("main.prism");
    fs::write(
        &main,
        r#"
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 0) => 2)
  (if (> x 0) (ret 1) (ret 2)))
(fn g ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 0) => 10) (example (x 5) => 5)
  (let ((y u32 x)) (if (== y 0) (ret 10) y)))
"#,
    )
    .unwrap();
    let out = dir.join("out.py");
    let (code, stdout) = prism(&[
        "build",
        main.to_str().unwrap(),
        "--profile",
        "v10",
        "--target",
        "python",
        "-o",
        out.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(code, Some(0), "{}", stdout);
    let run = Command::new("python")
        .arg(&out)
        .output()
        .or_else(|_| Command::new("py").arg("-3").arg(&out).output());
    let run = run.expect("python interpreter");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "{}", text);
    assert!(text.contains("OK"), "{}", text);
}
