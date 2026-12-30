use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use prism::v10::check::{check_source, explain_source};
use prism::v10::Profile;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn codes(profile: Profile, src: &str) -> Vec<String> {
    let c = check_source(profile, src, None);
    c.diagnostics.iter().map(|d| d.code.clone()).collect()
}

fn has(profile: Profile, src: &str, code: &str) -> bool {
    codes(profile, src).iter().any(|c| c == code)
}

fn lib_dir(name: &str, source: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prism_v10_test_{}_{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{}.prism", name)), source).unwrap();
    dir
}

#[test]
fn v10_new_scalars_casts_and_ranges() {
    let src = r#"
(fn scalar_types ((a u8) (b u16) (c u32) (d u64) (e i32) (f i64) (g f64) (h bool)) -> bool
  (cap none)
  (pre true)
  (post true)
  (example (a 1) (b 2) (c 3) (d 4) (e 5) (f 6) (g 1.5) (h true) => true)
  (example (a 7) (b 8) (c 9) (d 10) (e 11) (f 12) (g 2.5) (h false) => false)
  (let ((x1 u8 (to-u8 e))
        (x2 u16 (to-u16 c))
        (x3 u32 (to-u32 b))
        (x4 u64 (to-u64 a))
        (x5 i32 (to-i32 a))
        (x6 i64 (to-i64 c))
        (x7 f64 (to-f64 f)))
    h))
"#;
    assert!(
        codes(Profile::V10, src).is_empty(),
        "{:?}",
        codes(Profile::V10, src)
    );
    // Mixed arithmetic is rejected: no implicit casts.
    let mixed = r#"
(fn bad ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 3)
  (let ((y i64 1)) (+ x y)))
"#;
    assert!(has(Profile::V10, mixed, "E_TYPE"));
    // Integer literal range is checked against the expected type.
    let bad_range = r#"
(fn bad_lit ((x u8)) -> u8 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) 256)
"#;
    assert!(has(Profile::V10, bad_range, "E_LITERAL"));
}

#[test]
fn sw_gb_arrays_bytes_map_filter_fold_and_empty_array() {
    let src = r#"
(fn is_even ((x u32)) -> bool (cap none) (pre true) (post true)
  (example (x 2) => true) (example (x 3) => false) (== (* (/ x 2) 2) x))
(fn double ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 0) => 0) (example (x 21) => 42) (* x 2))
(fn add250 ((acc u32) (x u32)) -> u32 (cap none) (pre true) (post true)
  (example (acc 0) (x 5) => 5) (example (acc 7) (x 8) => 15) (+ acc x))
(fn sum8 ((a (arr u32 8))) -> u32 (cap none) (pre true) (post true)
  (example (a (array-cap 8 1 2 3)) => 6) (example (a (array-cap 8)) => 0)
  (fold add250 0 a))
(fn count_even ((a (arr u32 8))) -> u32 (cap none) (pre true) (post true)
  (example (a (array-cap 8 1 2 3 4)) => 2) (example (a (array-cap 8 1 3)) => 0)
  (len (filter is_even a)))
(fn doubled_sum ((a (arr u32 8))) -> u32 (cap none) (pre true) (post true)
  (example (a (array-cap 8 1 2 3)) => 12) (example (a (array-cap 8)) => 0)
  (fold add250 0 (map double a)))
(fn blen ((b (bytes 8))) -> u32 (cap none) (pre true) (post true)
  (example (b b"abc") => 3) (example (b b"") => 0) (bytes-len b))
(fn bget ((b (bytes 8)) (i u32)) -> u8 (cap none) (pre true) (post true)
  (example (b b"ABC") (i 1) => 66) (example (b b"ABC") (i 9) => 0)
  (byte-at-or b i 0))
(fn empty_arr ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 7) => 7) (example (x 0) => 0)
  (let ((a (arr u32 4) (array-cap 4))) (let ((b (arr u32 4) (set-or a 0 x))) (get-or b 0 0))))
"#;
    let c = check_source(Profile::SwGb, src, None);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    assert_eq!(c.functions, 9);
    let bad_empty = r#"
(fn bad () -> u32 (cap none) (pre true) (post true)
  (example => 1) (example => 2) (len (array-cap 4)))
"#;
    assert!(has(Profile::SwGb, bad_empty, "E_TYPE"));
    assert!(has(
        Profile::SwGb,
        "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (example => 2) (array))",
        "E_ARRAY_LEN"
    ));
    assert!(has(Profile::SwGb, "(fn f () -> u32 (cap none) (pre true) (post true) (example => 1) (example => 2) (let ((a (arr u32 0) (array-cap 0))) 1))", "E_ARRAY_LEN"));
}

#[test]
fn sw_gb_imported_callbacks_and_callback_errors() {
    let lib = r#"
(lib oklib (export twice is_pos addp))
(fn twice ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 2) (example (x 2) => 4) (+ x x))
(fn is_pos ((x u32)) -> bool (cap none) (pre true) (post true)
  (example (x 1) => true) (example (x 0) => false) (> x 0))
(fn addp ((acc u32) (x u32)) -> u32 (cap none) (pre true) (post true)
  (example (acc 0) (x 1) => 1) (example (acc 2) (x 3) => 5) (+ acc x))
(fn hidden ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
"#;
    let dir = lib_dir("oklib", lib);
    let src = r#"
(use "oklib" (twice as one) (is_pos) (addp))
(fn use_ops ((a (arr u32 4))) -> u32 (cap none) (pre true) (post true)
  (example (a (array-cap 4 1 2 3 4)) => 20) (example (a (array-cap 4)) => 0)
  (fold addp 0 (map one (filter is_pos a))))
"#;
    let c = check_source(Profile::SwGb, src, Some(&dir));
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    let bad_import = r#"
(use "oklib" (hidden))
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) (call hidden x))
"#;
    let c2 = check_source(Profile::SwGb, bad_import, Some(&dir));
    assert!(
        c2.diagnostics.iter().any(|d| d.code == "E_IMPORT"),
        "{:?}",
        c2.diagnostics
    );
    let bad_cb = r#"
(fn f ((a (arr u32 4))) -> (arr u32 4) (cap none) (pre true) (post true)
  (example (a (array-cap 4 1 2 3 4)) => (array-cap 4 1 2 3 4))
  (example (a (array-cap 4)) => (array-cap 4)) (map missing a))
"#;
    assert!(has(Profile::V10, bad_cb, "E_UNKNOWN_FN"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sw_gb_profile_rules_caps_types_and_contracts() {
    let no_contracts =
        "(fn f ((x u32)) -> u32 (cap none) (example (x 1) => 1) (example (x 2) => 2) x)";
    assert!(has(Profile::SwGb, no_contracts, "E_SW_GB_CONTRACT"));
    let str_type = "(fn f ((s str)) -> u32 (cap none) (pre true) (post true) (example (s \"x\") => 1) (example (s \"y\") => 2) 1)";
    assert!(has(Profile::SwGb, str_type, "E_SW_GB_TYPE"));
    assert!(has(Profile::SwGb, str_type, "E_SW_GB_TYPE"));
    let bare_bytes = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) (let ((b bytes b\"OK\")) x))";
    assert!(has(Profile::SwGb, bare_bytes, "E_BYTES_CAP"));
    let fs_cap = "(fn f ((x u32)) -> u32 (cap fs_read) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)";
    assert!(has(Profile::SwGb, fs_cap, "E_SW_GB_CAP"));
    let io_in_none = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) (let ((p bool (file-exists \"x\"))) x))";
    assert!(has(Profile::SwGb, io_in_none, "E_SW_GB_CAP"));
    let nested = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) (let ((a (arr (arr u32 2) 2) (array-cap 2 (array 1 2) (array 3 4)))) x))";
    assert!(has(Profile::V10, nested, "E_ARRAY_NESTED"));
    let elem = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) (let ((a (arr str 2) (array-cap 2 \"a\" \"b\"))) x))";
    assert!(has(Profile::V10, elem, "E_ARRAY_ELEM"));
    let bad_bytes = "(fn f ((x u32)) -> u32 (cap none) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) (let ((b (bytes 1) b\"AB\")) x))";
    assert!(has(Profile::SwGb, bad_bytes, "E_BYTES_CAP"));
    let bad_cb = "(fn cb ((x u32)) -> u32 (cap fs_read) (pre true) (post true) (example (x 1) => 1) (example (x 2) => 2) x)\n(fn f ((a (arr u32 4))) -> u32 (cap none) (pre true) (post true) (example (a (array-cap 4 1 2 3 4)) => 1) (example (a (array-cap 4)) => 0) (fold cb 0 a))";
    assert!(has(Profile::V10, bad_cb, "E_CAP_DENIED"));
    assert!(has(Profile::SwGb, bad_cb, "E_SW_GB_CAP"));
}

#[test]
fn coarse_taint_container_and_implicit_write() {
    let path_taint = r#"
(fn f ((x u32)) -> bool (cap fs_write) (pre true) (post true)
  (example (x 1) => true) (example (x 2) => true)
  (let ((p bool (write-file (read-file "notes/in.txt") "x"))) true))
"#;
    assert!(has(Profile::V10, path_taint, "E_TAINT_PATH"));
    let implicit = r#"
(fn taint_gate ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (let ((b bool (== (read-file "notes/in.txt") "go"))
        (a (arr bool 2) (array-cap 2 b false)))
    (if (get-or a 0 false)
      (let ((w bool (write-file "reports/out.txt" "x"))) true)
      true)))
"#;
    assert!(
        has(Profile::V10, implicit, "E_TAINT_IMPLICIT"),
        "{:?}",
        codes(Profile::V10, implicit)
    );
    let write_branch = r#"
(fn taint_branch ((mode u32)) -> bool
  (cap fs_write) (pre true) (post true)
  (example (mode 1) => true) (example (mode 2) => true)
  (if (== (read-file "notes/in.txt") "go")
    (let ((w bool (write-file "reports/out.txt" "x"))) true)
    true))
"#;
    assert!(has(Profile::V10, write_branch, "E_TAINT_IMPLICIT"));
}

#[test]
fn sw_gb_stack_budget_and_call_chain() {
    let big = r#"
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 1048576) b"OK")) x))
"#;
    assert!(has(Profile::SwGb, big, "E_STACK_BUDGET"));
    let chain = r#"
(fn callee ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 40000) b"OK")) x))
(fn caller ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 40000) b"OK")) (call callee x)))
"#;
    assert!(has(Profile::SwGb, chain, "E_STACK_BUDGET"));
    let small = r#"
(fn f ((x u32)) -> u32 (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  (let ((buf (bytes 8) b"OK")) x))
"#;
    assert!(!has(Profile::SwGb, small, "E_STACK_BUDGET"));
}

#[test]
fn explain_traces_r23_to_r28_for_v10_profiles() {
    let src = r#"
(fn f ((x u32)) -> u32
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2) x)
"#;
    let report = explain_source(Profile::SwGb, src, None);
    assert!(report.ok, "{:?}", report.diagnostics);
    assert_eq!(report.rules.len(), 28);
    for id in ["R01", "R22", "R23", "R24", "R25", "R26", "R27", "R28"] {
        assert!(report.rules.iter().any(|r| r.id == id), "missing {}", id);
    }
    assert!(report
        .rules
        .iter()
        .filter(|r| r.id >= "R23")
        .all(|r| r.status == "pass"));
    let report_v09 =
        prism::explain::explain_source_with_mode(src, None, prism::diagnostics::DiagMode::Full);
    assert_eq!(report_v09.rules.len(), 22);
}
