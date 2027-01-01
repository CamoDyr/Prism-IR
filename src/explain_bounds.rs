//! Profile- and target-aware values used by explain report rendering.

use crate::diagnostics::json_escape;
use crate::explain::ExplainReport;

fn js(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

pub(crate) fn json_hash(s: &str) -> String {
    if s.is_empty() {
        "null".into()
    } else {
        js(s)
    }
}

pub(crate) fn report_profile(r: &ExplainReport) -> &str {
    if r.profile.is_empty() {
        "v09"
    } else {
        &r.profile
    }
}

pub(crate) fn report_target(r: &ExplainReport) -> &str {
    if r.target.is_empty() {
        "rust"
    } else {
        &r.target
    }
}

pub(crate) fn code_hash(r: &ExplainReport) -> &str {
    if r.code_sha256.is_empty() && report_target(r) != "python" {
        &r.rust_sha256
    } else {
        &r.code_sha256
    }
}

pub(crate) fn resource_bounds_json(r: &ExplainReport) -> String {
    let profile = report_profile(r);
    let fuel_param = if report_target(r) == "python" {
        "fuel: list[int]"
    } else {
        "fuel: &mut u64"
    };
    let fuel_default = if profile == "v09" { 100000 } else { 100010 };
    let (file_bytes, total_write) = match profile {
        "sw-gb" => ("null", "null"),
        // v0.9 and v1.0 generated runtimes both enforce 1 MiB per file and a
        // 5 MiB per-run total write quota.
        _ => ("1048576", "5242880"),
    };
    format!(
        "{{\"fuel_param\":{},\"fuel_default\":{},\"max_call_depth\":64,\"fs_max_file_bytes\":{},\"fs_max_total_write_bytes\":{},\"taint_rule\":\"E_TAINT_PATH\"}}",
        js(fuel_param),
        fuel_default,
        file_bytes,
        total_write
    )
}
