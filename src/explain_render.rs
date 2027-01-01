//! JSON and Markdown renderers for the deterministic verification report.

use crate::diagnostics::json_escape;
use crate::explain::{CapabilityRow, ContractRow, ExplainReport};
use crate::explain_bounds::{
    code_hash, json_hash, report_profile, report_target, resource_bounds_json,
};

fn js(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

fn json_cap(c: &CapabilityRow) -> String {
    format!(
        "    {{\"module\":{},\"function\":{},\"declared\":{},\"allowed_io\":{},\"actual_io\":{},\"status\":{}}}",
        js(&c.module), js(&c.function), js(&c.declared), js(&c.allowed_io), js(&c.actual_io), js(&c.status)
    )
}

fn json_contract(c: &ContractRow) -> String {
    format!(
        "    {{\"module\":{},\"function\":{},\"kind\":{},\"expr\":{},\"line\":{},\"col\":{},\"status\":{},\"static_proven\":{},\"evidence\":{},\"runtime_assert\":{}}}",
        js(&c.module), js(&c.function), js(&c.kind), js(&c.expr), c.line, c.col,
        js(&c.status), c.static_proven, js(&c.evidence), js(&c.runtime_assert)
    )
}

fn json_diag(d: &crate::diagnostics::Diagnostic) -> String {
    format!(
        "    {{\"code\":{},\"node\":{},\"line\":{},\"col\":{},\"message\":{},\"hint\":{}}}",
        js(&d.code),
        js(&d.node),
        d.line,
        d.col,
        js(&d.message),
        js(&d.hint)
    )
}

fn json_rules(r: &ExplainReport) -> String {
    r.rules
        .iter()
        .map(|x| {
            format!(
                "    {{\"id\":{},\"title\":{},\"category\":{},\"status\":{},\"evidence\":{}}}",
                js(x.id),
                js(x.title),
                js(x.category),
                js(x.status),
                js(&x.evidence)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n")
}

pub fn render_json(r: &ExplainReport) -> String {
    let caps = r
        .capabilities
        .iter()
        .map(json_cap)
        .collect::<Vec<_>>()
        .join(",\n");
    let contracts = r
        .contracts
        .iter()
        .map(json_contract)
        .collect::<Vec<_>>()
        .join(",\n");
    let diags = r
        .diagnostics
        .iter()
        .map(json_diag)
        .collect::<Vec<_>>()
        .join(",\n");
    let profile = report_profile(r);
    let target = report_target(r);
    let rust_hash = if target == "python" {
        "null".into()
    } else {
        json_hash(&r.rust_sha256)
    };
    format!(
        "{{\n  \"schema\": \"prism.explain/1\",\n  \"compiler_version\": \"{}\",\n  \"product_version\": \"{}\",\n  \"hardening\": \"{}\",\n  \"profile\": \"{}\",\n  \"target\": \"{}\",\n  \"status\": \"{}\",\n  \"source_sha256\": \"{}\",\n  \"summary\": {{\"modules\": {}, \"functions\": {}, \"tests\": {}}},\n  \"resource_bounds\": {},\n  \"capabilities\": [\n{}\n  ],\n  \"contracts\": [\n{}\n  ],\n  \"rules\": [\n{}\n  ],\n  \"diagnostics\": [\n{}\n  ],\n  \"hashes\": {{\"code_sha256\": {}, \"rust_sha256\": {}, \"manifest_sha256\": {}}}\n}}\n",
        crate::COMPILER_VERSION,
        crate::PRODUCT_VERSION,
        if profile == "v09" { "v0.6" } else { "v1.0" },
        profile,
        target,
        if r.ok { "ok" } else { "error" },
        r.source_sha256,
        r.modules,
        r.functions,
        r.tests,
        resource_bounds_json(r),
        caps,
        contracts,
        json_rules(r),
        diags,
        json_hash(code_hash(r)),
        rust_hash,
        json_hash(&r.manifest_sha256)
    )
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn render_markdown(r: &ExplainReport) -> String {
    let mut out = String::new();
    out.push_str("# Prism-IR Verification Report\n\n");
    out.push_str(&format!(
        "- Status: **{}**\n",
        if r.ok { "OK" } else { "ERROR" }
    ));
    out.push_str(&format!(
        "- Compiler: prism {} (product {}; profile {}; target {})\n",
        crate::COMPILER_VERSION,
        crate::PRODUCT_VERSION,
        report_profile(r),
        report_target(r)
    ));
    out.push_str(&format!("- Source SHA-256: `{}`\n", r.source_sha256));
    out.push_str(&format!(
        "- Modules: {}; functions: {}; generated tests: {}\n",
        r.modules, r.functions, r.tests
    ));
    if r.ok && !code_hash(r).is_empty() {
        let label = match report_target(r) {
            "python" => "Generated Python",
            "rust-nostd" => "Generated Rust (no_std)",
            _ => "Generated Rust",
        };
        out.push_str(&format!("- {} SHA-256: `{}`\n", label, code_hash(r)));
    }
    if r.ok && !r.manifest_sha256.is_empty() {
        out.push_str(&format!("- Manifest SHA-256: `{}`\n", r.manifest_sha256));
    }
    out.push_str("\n## Resource bounds\n\n");
    out.push_str("| Runtime guard | Limit |\n|---|---|\n");
    let fuel_param = if report_target(r) == "python" {
        "fuel: list[int]"
    } else {
        "fuel: &mut u64"
    };
    let fuel_default = if report_profile(r) == "v09" {
        "100_000"
    } else {
        "100_010"
    };
    out.push_str(&format!(
        "| Fuel parameter | `{}` in every user function |\n",
        fuel_param
    ));
    out.push_str(&format!(
        "| Default fuel per call chain | `{}` steps |\n",
        fuel_default
    ));
    out.push_str("| Loop fuel | charged on loop entry and every iteration |\n");
    out.push_str("| Max call depth | `64` |\n");
    match report_profile(r) {
        "sw-gb" => {
            out.push_str("| File I/O | not applicable (`cap none` only) |\n");
        }
        "v09" => {
            out.push_str("| Sandbox max single file | `1_048_576` bytes (1 MiB) |\n");
            out.push_str("| Sandbox max total write | `5_242_880` bytes (5 MiB) |\n");
        }
        _ => {
            out.push_str("| Sandbox max single file | `1_048_576` bytes (1 MiB) |\n");
            out.push_str("| Sandbox max total write | not enforced by generated runtime |\n");
        }
    }
    if report_profile(r) != "sw-gb" {
        out.push_str(
            "| I/O taint rule | `E_TAINT_PATH`: `read-file` data may never be used as a path |\n",
        );
    }

    out.push_str("\n## 1. Requested capabilities\n\n");
    if r.capabilities.is_empty() {
        out.push_str("_No analyzed functions (compilation failed)._ \n");
    } else {
        out.push_str(
            "| Module | Function | Declared cap | Allowed I/O | Actual I/O used | Verdict |\n",
        );
        out.push_str("|---|---|---|---|---|---|\n");
        for c in &r.capabilities {
            out.push_str(&format!(
                "| {} | `{}` | `{}` | {} | {} | {} |\n",
                md_cell(&c.module),
                md_cell(&c.function),
                md_cell(&c.declared),
                md_cell(&c.allowed_io),
                md_cell(&c.actual_io),
                md_cell(&c.status)
            ));
        }
    }

    out.push_str("\n## 2. Contract verification (pre / post)\n\n");
    let total = r.contracts.len();
    let static_n = r.contracts.iter().filter(|c| c.static_proven).count();
    let runtime_n = total - static_n;
    out.push_str(&format!(
        "Contracts: **{} total**, **{} statically proven**, **{} runtime-checked** (runtime asserts are always emitted as defense in depth).\n\n",
        total, static_n, runtime_n
    ));
    if r.contracts.is_empty() {
        out.push_str("_No contracts analyzed._ \n");
    } else {
        out.push_str(
            "| Module | Function | Kind | Contract | Loc | Status | Evidence / runtime assert |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|\n");
        for c in &r.contracts {
            let detail = if c.static_proven {
                format!("{}; runtime assert also emitted", c.evidence)
            } else {
                format!("{}: `{}`", c.evidence, c.runtime_assert)
            };
            out.push_str(&format!(
                "| {} | `{}` | {} | `{}` | {}:{} | **{}** | {} |\n",
                md_cell(&c.module),
                md_cell(&c.function),
                c.kind,
                md_cell(&c.expr),
                c.line,
                c.col,
                c.status,
                md_cell(&detail)
            ));
        }
    }

    out.push_str(&format!(
        "\n## 3. Trace of all {} safety rules\n\n",
        r.rules.len()
    ));
    out.push_str("| ID | Rule | Category | Status | Evidence |\n|---|---|---|---|---|\n");
    for rule in &r.rules {
        out.push_str(&format!(
            "| {} | {} | {} | **{}** | {} |\n",
            rule.id,
            md_cell(rule.title),
            rule.category,
            rule.status,
            md_cell(&rule.evidence)
        ));
    }

    if !r.diagnostics.is_empty() {
        out.push_str("\n## Diagnostics\n\n");
        for d in &r.diagnostics {
            out.push_str(&format!(
                "- `{}` at {}:{} `{}`: {} (hint: {})\n",
                d.code, d.line, d.col, d.node, d.message, d.hint
            ));
        }
    }
    out.push_str(&format!(
        "\n_Rule trace: R01..{} recorded ({} entries)._\n",
        r.rules.last().map(|rule| rule.id).unwrap_or("R00"),
        r.rules.len()
    ));
    out
}
