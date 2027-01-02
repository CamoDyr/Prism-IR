//! Human-readable VibeMap "Zero-Trust Module X-Ray" renderer.

use crate::vibemap::ProgramMap;

fn pct(used: usize, budget: usize) -> String {
    if budget == 0 {
        return "0.0%".into();
    }
    format!("{:.1}%", (used as f64) * 100.0 / (budget as f64))
}

fn taint_label(node: &crate::vibemap::MapNode) -> String {
    let mut bits = Vec::new();
    if !node.taint.params.is_empty() {
        bits.push(format!("params[{}]", node.taint.params.join(",")));
    }
    if node.taint.ret {
        bits.push("return".into());
    }
    if node.taint.writes {
        bits.push("write-sink".into());
    }
    if bits.is_empty() {
        "clean".into()
    } else {
        bits.join(" ")
    }
}

pub fn render_text(map: &ProgramMap, file: &str) -> String {
    let mut out = String::new();
    out.push_str("VibeMap — Zero-Trust Module X-Ray\n");
    out.push_str("==================================\n");
    out.push_str(&format!("File:    {}\n", file));
    out.push_str(&format!(
        "Profile: {}    SHA-256: {}\n",
        map.profile, map.source_sha256
    ));
    if map.diagnostics.is_empty() {
        out.push_str("Status:  clean\n\n");
    } else {
        out.push_str(&format!(
            "Status:  diagnostics={} [{}]\n\n",
            map.diagnostics.len(),
            map.diagnostics.join(", ")
        ));
    }
    let mut cap_none = 0usize;
    let mut cap_read = 0usize;
    let mut cap_write = 0usize;
    for n in &map.nodes {
        match n.cap.as_str() {
            "fs_read" => cap_read += 1,
            "fs_write" => cap_write += 1,
            _ => cap_none += 1,
        }
    }
    out.push_str(&format!(
        "Capabilities: none={} fs_read={} fs_write={}\n",
        cap_none, cap_read, cap_write
    ));
    out.push_str(&format!(
        "Taint:        tainted_functions={} params={} returns={} write_sinks={}\n",
        map.taint.tainted_functions,
        map.taint.tainted_params,
        map.taint.tainted_returns,
        map.taint.write_sinks
    ));
    match map.stack_budget_bytes {
        Some(budget) => out.push_str(&format!(
            "Stack:        used {} B / {} B ({})  |  Call depth: {} / 64\n\n",
            map.stack_used_bytes,
            budget,
            pct(map.stack_used_bytes, budget),
            map.max_call_depth
        )),
        None => out.push_str(&format!(
            "Stack:        used {} B (no static stack budget for this profile)  |  Call depth: {} / 64\n\n",
            map.stack_used_bytes, map.max_call_depth
        )),
    }
    out.push_str(&format!("Functions ({}):\n", map.nodes.len()));
    for n in &map.nodes {
        out.push_str(&format!(
            "  fn {}  [{}]  stack={}B depth={}  contracts={}pre/{}post/{}ex  taint={}\n",
            n.signature,
            n.cap,
            n.stack_bytes,
            n.call_depth,
            n.pre,
            n.post,
            n.examples,
            taint_label(n)
        ));
        if !n.io_forms.is_empty() {
            out.push_str(&format!("    io: {}\n", n.io_forms.join(", ")));
        }
        if !n.pre_exprs.is_empty() {
            out.push_str(&format!("    pre:  {}\n", n.pre_exprs.join("; ")));
        }
        if !n.post_exprs.is_empty() {
            out.push_str(&format!("    post: {}\n", n.post_exprs.join("; ")));
        }
    }
    if !map.edges.is_empty() {
        out.push_str(&format!("\nCall graph ({} edges):\n", map.edges.len()));
        for e in &map.edges {
            let suffix = if e.count > 1 {
                format!(" (x{})", e.count)
            } else {
                String::new()
            };
            out.push_str(&format!("  {} -> {}{}\n", e.from, e.to, suffix));
        }
    }
    out
}
