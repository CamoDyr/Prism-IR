//! JSON and Mermaid renderers for VibeMap Native (`prism map`).

use crate::diagnostics::json_escape;
use crate::vibemap::{MapNode, ProgramMap};

fn js(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

fn json_str_list(items: &[String]) -> String {
    items.iter().map(|x| js(x)).collect::<Vec<_>>().join(",")
}

fn json_module(m: &crate::vibemap::MapModule) -> String {
    format!(
        "    {{\"name\":{},\"kind\":{},\"file\":{},\"sha256\":{},\"exports\":[{}],\"functions\":{}}}",
        js(&m.name),
        js(m.kind),
        js(&m.file),
        js(&m.sha256),
        json_str_list(&m.exports),
        m.functions
    )
}

fn json_node(n: &MapNode) -> String {
    format!(
        "    {{\"id\":{},\"module\":{},\"name\":{},\"cap\":{},\"params\":[{}],\"ret\":{},\"line\":{},\"col\":{},\"pre\":{},\"post\":{},\"examples\":{},\"exported\":{},\"has_loop\":{},\"io_forms\":[{}],\"calls\":[{}],\"callers\":[{}],\"signature\":{},\"pre_exprs\":[{}],\"post_exprs\":[{}],\"stack_bytes\":{},\"call_depth\":{},\"taint\":{{\"params\":[{}],\"ret\":{},\"writes\":{}}}}}",
        js(&n.id),
        js(&n.module),
        js(&n.name),
        js(&n.cap),
        json_str_list(&n.params),
        js(&n.ret),
        n.line,
        n.col,
        n.pre,
        n.post,
        n.examples,
        n.exported,
        n.has_loop,
        json_str_list(&n.io_forms),
        json_str_list(&n.calls),
        json_str_list(&n.callers),
        js(&n.signature),
        json_str_list(&n.pre_exprs),
        json_str_list(&n.post_exprs),
        n.stack_bytes,
        n.call_depth,
        json_str_list(&n.taint.params),
        n.taint.ret,
        n.taint.writes
    )
}

fn json_edge(e: &crate::vibemap::MapEdge) -> String {
    format!(
        "    {{\"from\":{},\"to\":{},\"line\":{},\"col\":{},\"count\":{}}}",
        js(&e.from),
        js(&e.to),
        e.line,
        e.col,
        e.count
    )
}

pub fn render_json(m: &ProgramMap) -> String {
    let mods = m
        .modules
        .iter()
        .map(json_module)
        .collect::<Vec<_>>()
        .join(",\n");
    let nodes = m
        .nodes
        .iter()
        .map(json_node)
        .collect::<Vec<_>>()
        .join(",\n");
    let edges = m
        .edges
        .iter()
        .map(json_edge)
        .collect::<Vec<_>>()
        .join(",\n");
    let cap_count = |cap: &str| m.nodes.iter().filter(|n| n.cap == cap).count();
    let loops = m.nodes.iter().filter(|n| n.has_loop).count();
    let io_fns = m.nodes.iter().filter(|n| !n.io_forms.is_empty()).count();
    let budget = match m.stack_budget_bytes {
        Some(v) => v.to_string(),
        None => "null".into(),
    };
    let diags = json_str_list(&m.diagnostics);
    format!(
        "{{\n  \"schema\": \"prism.map/1\",\n  \"generator\": \"VibeMap Native MVP\",\n  \"compiler_version\": \"1.0.0\",\n  \"hardening\": \"v0.6\",\n  \"profile\": {},\n  \"fuel\": {{\"default\": 100000, \"max_call_depth\": 64}},\n  \"source_sha256\": \"{}\",\n  \"summary\": {{\"modules\": {}, \"functions\": {}, \"tests\": {}, \"edges\": {}, \"call_sites\": {}, \"loop_functions\": {}, \"io_functions\": {}, \"by_capability\": {{\"none\": {}, \"fs_read\": {}, \"fs_write\": {}}}, \"stack_budget_bytes\": {}, \"stack_used_bytes\": {}, \"max_call_depth\": {}, \"taint\": {{\"tainted_functions\": {}, \"tainted_params\": {}, \"tainted_returns\": {}, \"write_sinks\": {}}}, \"diagnostics\": [{}]}},\n  \"modules\": [\n{}\n  ],\n  \"nodes\": [\n{}\n  ],\n  \"edges\": [\n{}\n  ]\n}}\n",
        js(&m.profile),
        m.source_sha256,
        m.modules.len(),
        m.functions,
        m.tests,
        m.edges.len(),
        m.call_sites,
        loops,
        io_fns,
        cap_count("none"),
        cap_count("fs_read"),
        cap_count("fs_write"),
        budget,
        m.stack_used_bytes,
        m.max_call_depth,
        m.taint.tainted_functions,
        m.taint.tainted_params,
        m.taint.tainted_returns,
        m.taint.write_sinks,
        diags,
        mods,
        nodes,
        edges
    )
}

fn mermaid_label(n: &MapNode) -> String {
    let mut label = format!("{} : {} -> {}", n.name, n.cap, n.ret);
    if n.has_loop {
        label.push_str(" [loop]");
    }
    if !n.io_forms.is_empty() {
        label.push_str(&format!(" [io: {}]", n.io_forms.join("+")));
    }
    label.replace('"', "'")
}

pub fn render_mermaid(m: &ProgramMap) -> String {
    let mut out = String::from("flowchart LR\n");
    out.push_str("%% Prism-IR VibeMap Native MVP (prism.map/1)\n");
    out.push_str("%% fuel: default=100000 max_call_depth=64\n");
    let budget = m
        .stack_budget_bytes
        .map(|v| v.to_string())
        .unwrap_or_else(|| "n/a".into());
    out.push_str(&format!(
        "%% profile={} stack={}/{} depth={}/64 taint(funcs={} params={} returns={} writes={}) diagnostics={}\n",
        m.profile,
        m.stack_used_bytes,
        budget,
        m.max_call_depth,
        m.taint.tainted_functions,
        m.taint.tainted_params,
        m.taint.tainted_returns,
        m.taint.write_sinks,
        m.diagnostics.len()
    ));
    for (mi, module) in m.modules.iter().enumerate() {
        out.push_str(&format!(
            "    subgraph mod_{}[\"{} ({})\"]\n",
            mi, module.name, module.kind
        ));
        for (ni, node) in m.nodes.iter().enumerate() {
            if node.module == module.name {
                out.push_str(&format!("        n{}[\"{}\"]\n", ni, mermaid_label(node)));
            }
        }
        out.push_str("    end\n");
    }
    let index: std::collections::HashMap<&str, usize> = m
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    for e in &m.edges {
        if let (Some(&a), Some(&b)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) {
            if e.count > 1 {
                out.push_str(&format!("    n{} -->|x{}| n{}\n", a, e.count, b));
            } else {
                out.push_str(&format!("    n{} --> n{}\n", a, b));
            }
        }
    }
    out.push_str("    classDef cap_none fill:#1e293b,stroke:#64748b,color:#f8fafc;\n");
    out.push_str("    classDef cap_fs_read fill:#0e2a47,stroke:#38bdf8,color:#f8fafc;\n");
    out.push_str("    classDef cap_fs_write fill:#3b2a12,stroke:#f59e0b,color:#f8fafc;\n");
    for (ni, node) in m.nodes.iter().enumerate() {
        let cls = match node.cap.as_str() {
            "fs_read" => "cap_fs_read",
            "fs_write" => "cap_fs_write",
            _ => "cap_none",
        };
        out.push_str(&format!("    class n{} {};\n", ni, cls));
    }
    out
}

pub fn render_html(m: &ProgramMap) -> String {
    let data = render_json(m);
    crate::vibemap_html::render(&data)
}
