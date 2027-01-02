//! `prism_inspect_map` (VibeMap) tool implementation for v09/v10/sw-gb.
use crate::diagnostics::DiagMode;
use crate::mcp_exec;
use crate::mcp_json::{arr, b, n, obj, s, Json};
use crate::mcp_tools::{
    check_keys, error_outcome, get_code, optional_str, simple_error, ToolContext, ToolOutcome,
};

fn map_detail(map: &crate::vibemap::ProgramMap) -> Vec<(String, Json)> {
    let caps = map
        .nodes
        .iter()
        .map(|x| {
            obj(vec![
                ("id", s(&x.id)),
                ("module", s(&x.module)),
                ("name", s(&x.name)),
                ("signature", s(&x.signature)),
                ("cap", s(&x.cap)),
                ("pre", n(x.pre as i64)),
                ("post", n(x.post as i64)),
                ("examples", n(x.examples as i64)),
                ("pre_exprs", arr(x.pre_exprs.iter().map(|v| s(v)).collect())),
                (
                    "post_exprs",
                    arr(x.post_exprs.iter().map(|v| s(v)).collect()),
                ),
                ("has_loop", b(x.has_loop)),
                ("io_forms", arr(x.io_forms.iter().map(|f| s(f)).collect())),
                ("calls", arr(x.calls.iter().map(|c| s(c)).collect())),
                ("callers", arr(x.callers.iter().map(|c| s(c)).collect())),
                ("stack_bytes", n(x.stack_bytes as i64)),
                ("call_depth", n(x.call_depth as i64)),
                (
                    "taint",
                    obj(vec![
                        ("params", arr(x.taint.params.iter().map(|p| s(p)).collect())),
                        ("ret", b(x.taint.ret)),
                        ("writes", b(x.taint.writes)),
                    ]),
                ),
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
    vec![
        ("profile".into(), s(&map.profile)),
        ("source_sha256".into(), s(&map.source_sha256)),
        (
            "stack".into(),
            obj(vec![
                (
                    "budget_bytes",
                    map.stack_budget_bytes
                        .map(|v| n(v as i64))
                        .unwrap_or(Json::Null),
                ),
                ("used_bytes", n(map.stack_used_bytes as i64)),
                ("max_call_depth", n(64)),
                ("used_call_depth", n(map.max_call_depth as i64)),
            ]),
        ),
        (
            "taint".into(),
            obj(vec![
                ("tainted_functions", n(map.taint.tainted_functions as i64)),
                ("tainted_params", n(map.taint.tainted_params as i64)),
                ("tainted_returns", n(map.taint.tainted_returns as i64)),
                ("write_sinks", n(map.taint.write_sinks as i64)),
            ]),
        ),
        (
            "diagnostics".into(),
            arr(map.diagnostics.iter().map(|d| s(d)).collect()),
        ),
        ("capabilities".into(), arr(caps)),
        ("edges".into(), arr(edges)),
    ]
}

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
    if !matches!(profile.as_str(), "v09" | "v10" | "sw-gb" | "auto") {
        return Ok(simple_error(
            "profile",
            "E_PROFILE_TARGET",
            &format!("Unsupported VibeMap profile '{}'", profile),
            "Use profile 'v09', 'v10', or 'sw-gb'.",
        ));
    }
    let lib = mcp_exec::resolve_lib_dir(&ctx.default_lib, &ctx.sandbox_root);
    let map = if profile == "auto" {
        crate::vibemap::build_map_auto(&code, lib.as_deref(), DiagMode::Compact).map(|(_, m)| m)
    } else {
        crate::vibemap::build_map_for_profile(&code, &profile, lib.as_deref(), DiagMode::Compact)
    };
    let map = match map {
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
            "%% contracts: pre={} post={}; caps: none={} fs_read={} fs_write={}\n",
            pre_total,
            post_total,
            cap_count("none"),
            cap_count("fs_read"),
            cap_count("fs_write")
        ));
    }
    let mut fields: Vec<(String, Json)> = vec![
        ("ok".into(), b(true)),
        ("status".into(), s("ok")),
        ("format".into(), s(&format)),
        ("fuel".into(), fuel),
        (
            "contracts".into(),
            obj(vec![
                ("pre", n(pre_total as i64)),
                ("post", n(post_total as i64)),
            ]),
        ),
        (
            "capability_counts".into(),
            obj(vec![
                ("none", n(cap_count("none") as i64)),
                ("fs_read", n(cap_count("fs_read") as i64)),
                ("fs_write", n(cap_count("fs_write") as i64)),
            ]),
        ),
        (
            "summary".into(),
            obj(vec![
                ("modules", n(map.modules.len() as i64)),
                ("functions", n(map.functions as i64)),
                ("edges", n(map.edges.len() as i64)),
                ("call_sites", n(map.call_sites as i64)),
                ("tests", n(map.tests as i64)),
                ("stack_used_bytes", n(map.stack_used_bytes as i64)),
                ("max_call_depth", n(map.max_call_depth as i64)),
            ]),
        ),
    ];
    fields.extend(map_detail(&map));
    Ok(ToolOutcome {
        is_error: false,
        text,
        structured: Json::Obj(fields),
    })
}
