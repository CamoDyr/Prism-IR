//! VibeMap Native data model: deterministic program/security map for Prism-IR.
//! Supports v09, v10 and sw-gb profiles.

use std::path::Path;

use crate::diagnostics::{DiagMode, Diagnostic};

pub const STACK_BUDGET_SWGB: usize = 65_536;

pub struct MapModule {
    pub name: String,
    pub kind: &'static str,
    pub file: String,
    pub sha256: String,
    pub exports: Vec<String>,
    pub functions: usize,
}

#[derive(Clone, Debug, Default)]
pub struct MapTaint {
    pub params: Vec<String>,
    pub ret: bool,
    pub writes: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MapTaintSummary {
    pub tainted_functions: usize,
    pub tainted_params: usize,
    pub tainted_returns: usize,
    pub write_sinks: usize,
}

pub struct MapNode {
    pub id: String,
    pub module: String,
    pub name: String,
    pub cap: String,
    pub params: Vec<String>,
    pub ret: String,
    pub line: usize,
    pub col: usize,
    pub pre: usize,
    pub post: usize,
    pub pre_exprs: Vec<String>,
    pub post_exprs: Vec<String>,
    pub examples: usize,
    pub exported: bool,
    pub has_loop: bool,
    pub io_forms: Vec<String>,
    pub calls: Vec<String>,
    pub callers: Vec<String>,
    pub signature: String,
    pub stack_bytes: usize,
    pub call_depth: usize,
    pub taint: MapTaint,
}

pub struct MapEdge {
    pub from: String,
    pub to: String,
    pub line: usize,
    pub col: usize,
    pub count: usize,
}

pub struct ProgramMap {
    pub profile: String,
    pub source_sha256: String,
    pub modules: Vec<MapModule>,
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    pub functions: usize,
    pub tests: usize,
    pub call_sites: usize,
    pub stack_budget_bytes: Option<usize>,
    pub stack_used_bytes: usize,
    pub max_call_depth: usize,
    pub taint: MapTaintSummary,
    pub diagnostics: Vec<String>,
}

impl ProgramMap {
    pub fn summarize_taint(&mut self) {
        let mut summary = MapTaintSummary::default();
        for node in &self.nodes {
            if !node.taint.params.is_empty() || node.taint.ret || node.taint.writes {
                summary.tainted_functions += 1;
            }
            summary.tainted_params += node.taint.params.len();
            summary.tainted_returns += usize::from(node.taint.ret);
            summary.write_sinks += usize::from(node.taint.writes);
        }
        self.taint = summary;
    }
}

pub fn build_map(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<ProgramMap, Vec<Diagnostic>> {
    crate::vibemap_legacy::build_v09(src, lib_dir, mode)
}

pub fn build_map_for_profile(
    src: &str,
    profile: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<ProgramMap, Vec<Diagnostic>> {
    match profile {
        "v09" => build_map(src, lib_dir, mode),
        "v10" => {
            crate::vibemap_v10::build_v10(src, lib_dir, crate::v10::profile::Profile::V10, mode)
        }
        "sw-gb" => {
            crate::vibemap_v10::build_v10(src, lib_dir, crate::v10::profile::Profile::SwGb, mode)
        }
        other => Err(vec![Diagnostic::new(
            "E_PROFILE_TARGET",
            "profile",
            1,
            1,
            format!("Unsupported VibeMap profile '{}'", other),
            "Use --profile v09, v10, or sw-gb (or auto).",
        )]),
    }
}

fn leading_marker(src: &str) -> Option<&'static str> {
    let mut text = String::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with(';') || trimmed.starts_with('#') {
            text.push_str(&trimmed.to_ascii_lowercase());
            text.push(' ');
            continue;
        }
        break;
    }
    if text.contains("sw-gb") || text.contains("sw_gb") {
        return Some("sw-gb");
    }
    if text.contains("v10") {
        return Some("v10");
    }
    if text.contains("v09") {
        return Some("v09");
    }
    None
}

pub fn build_map_auto(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<(String, ProgramMap), Vec<Diagnostic>> {
    if let Some(profile) = leading_marker(src) {
        return build_map_for_profile(src, profile, lib_dir, mode)
            .map(|m| (profile.to_string(), m));
    }
    if let Ok(map) = build_map(src, lib_dir, mode) {
        return Ok(("v09".to_string(), map));
    }
    let sw = crate::vibemap_v10::build_v10(src, lib_dir, crate::v10::profile::Profile::SwGb, mode);
    let v10 = crate::vibemap_v10::build_v10(src, lib_dir, crate::v10::profile::Profile::V10, mode);
    match (sw, v10) {
        (Ok(a), Ok(b)) => {
            let a_score = a.diagnostics.len();
            let b_score = b.diagnostics.len();
            if a_score < b_score
                || (a_score == b_score
                    && (src.contains("(bytes ") || src.contains("(arr "))
                    && !src.contains("fs_read")
                    && !src.contains("fs_write")
                    && !src.contains("(str"))
            {
                Ok(("sw-gb".to_string(), a))
            } else {
                Ok(("v10".to_string(), b))
            }
        }
        (Ok(a), Err(_)) => Ok(("sw-gb".to_string(), a)),
        (Err(_), Ok(b)) => Ok(("v10".to_string(), b)),
        (Err(mut e), Err(e2)) => {
            e.extend(e2);
            e.sort_by(|a, b| (a.line, a.col, &a.code).cmp(&(b.line, b.col, &b.code)));
            Err(e)
        }
    }
}
