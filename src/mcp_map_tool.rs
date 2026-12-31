//! `prism_inspect_map` tool implementation.

use crate::diagnostics::DiagMode;
use crate::mcp_exec;
use crate::mcp_json::{arr, b, n, obj, s, Json};
use crate::mcp_tools::{
    check_keys, error_outcome, get_code, optional_str, simple_error, ToolContext, ToolOutcome,
};

pub fn tool_inspect_map(ctx: &ToolContext, args: &Json) -> Result<ToolOutcome, String> {
    if let Err(d) = ctx.verify_sandbox() {
        return Ok(error_outcome("sandbox", &[d]));
    }
    check_keys(args, &["code", "format", "profile"])?;
    let code = get_code(args)?;
    let format = optional_str(args, "format", "mermaid")?;
    if !matches!(format.as_str(), "mermaid" | "json" | "html") {
        return Err("argument 'format' must be 'mermaid', 'json', or 'html'".into());
    }
    let profile = optional_str(args, "profile", "v09")?;
    if profile != "v09" {
        return Ok(simple_error(
            "profile",
            "E_PROFILE_TARGET",
            &format!("prism_inspect_map does not support profile '{}'", profile),
            "Use prism_inspect_map with profile 'v09', or prism_run/prism explain for v10/sw-gb.",
        ));
    }
    let lib = mcp_exec::resolve_lib_dir(&ctx.default_lib, &ctx.sandbox_root);
    let map = match crate::vibemap::build_map(&code, lib.as_deref(), DiagMode::Compact) {
        Ok(m) => m,
        Err(errors) => return Ok(error_outcome("map", &errors)),
    };
    let pre_total: usize = map.nodes.iter().map(|x| x.pre).sum();
    let post_total: usize = map.nodes.iter().map(|x| x.post).sum();
    let cap_count = |cap: &str| map.nodes.iter().filter(|x| x.cap == cap).count();
    let fuel = obj(vec![
        ("default", n(100_000)),
        ("max_call_depth", n(64)),
        (
            "charging",
            s("function entry + loop_bounded entry + every loop iteration"),
        ),
    ]);
    let mut text = match format.as_str() {
        "json" => crate::vibemap_render::render_json(&map),
        "html" => crate::vibemap_render::render_html(&map),
        _ => crate::vibemap_render::render_mermaid(&map),
    };
    if format == "mermaid" {
        text.push_str(&format!(
            "%% fuel: default=100000 max_call_depth=64; contracts: pre={} post={}; caps: none={} fs_read={} fs_write={}\n",
            pre_total,
            post_total,
            cap_count("none"),
            cap_count("fs_read"),
            cap_count("fs_write")
        ));
    }
    let caps = map
        .nodes
        .iter()
        .map(|x| {
            obj(vec![
                ("id", s(&x.id)),
                ("module", s(&x.module)),
                ("name", s(&x.name)),
                ("cap", s(&x.cap)),
                ("pre", n(x.pre as i64)),
                ("post", n(x.post as i64)),
                ("has_loop", b(x.has_loop)),
                ("io_forms", arr(x.io_forms.iter().map(|f| s(f)).collect())),
                ("calls", arr(x.calls.iter().map(|c| s(c)).collect())),
                ("callers", arr(x.callers.iter().map(|c| s(c)).collect())),
            ])
        })
        .collect();
    let edges = map
        .edges
        .iter()
        .map(|e| {
            obj(vec![
                ("from", s(&e.from)),
                ("to", s(&e.to)),
                ("count", n(e.count as i64)),
            ])
        })
        .collect();
    let structured = obj(vec![
        ("ok", b(true)),
        ("status", s("ok")),
        ("format", s(&format)),
        ("fuel", fuel),
        (
            "contracts",
            obj(vec![
                ("pre", n(pre_total as i64)),
                ("post", n(post_total as i64)),
            ]),
        ),
        (
            "capability_counts",
            obj(vec![
                ("none", n(cap_count("none") as i64)),
                ("fs_read", n(cap_count("fs_read") as i64)),
                ("fs_write", n(cap_count("fs_write") as i64)),
            ]),
        ),
        (
            "summary",
            obj(vec![
                ("modules", n(map.modules.len() as i64)),
                ("functions", n(map.functions as i64)),
                ("edges", n(map.edges.len() as i64)),
                ("call_sites", n(map.call_sites as i64)),
            ]),
        ),
        ("capabilities", arr(caps)),
        ("edges", arr(edges)),
    ]);
    Ok(ToolOutcome {
        is_error: false,
        text,
        structured,
    })
}
