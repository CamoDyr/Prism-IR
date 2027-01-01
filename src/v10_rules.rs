//! Deterministic R01..R28 trace for v10 and sw-gb profiles.

use crate::rules::RuleTrace;
use crate::v10::profile::Profile;

fn has_hex_hash(manifest: &str, field: &str) -> bool {
    let marker = format!("\"{}\"", field);
    let Some(pos) = manifest.find(&marker) else {
        return false;
    };
    let rest = &manifest[pos + marker.len()..];
    let Some(colon) = rest.find(':') else {
        return false;
    };
    let rest = &rest[colon + 1..];
    let Some(q1) = rest.find('"') else {
        return false;
    };
    let rest = &rest[q1 + 1..];
    let Some(q2) = rest.find('"') else {
        return false;
    };
    let value = &rest[..q2];
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

fn rule(
    id: &'static str,
    title: &'static str,
    category: &'static str,
    status: &'static str,
    evidence: String,
) -> RuleTrace {
    RuleTrace {
        id,
        title,
        category,
        status,
        evidence,
    }
}

pub fn trace(
    profile: Profile,
    ok: bool,
    diagnostics: usize,
    counts: (usize, usize, usize),
    code: Option<&str>,
    manifest: Option<&str>,
) -> Vec<RuleTrace> {
    let (modules, functions, tests) = counts;
    let specs: [(&'static str, &'static str, &'static str); 28] = [
        (
            "R01",
            "Lexical integrity (UTF-8, tokens, escapes, comments)",
            "lexical",
        ),
        (
            "R02",
            "Grammar and S-expression structural validity",
            "syntax",
        ),
        ("R03", "Module/function clause structure", "syntax"),
        (
            "R04",
            "Parenthesis balance and nesting depth <= 128",
            "syntax",
        ),
        ("R05", "Identifier hygiene and unique bindings", "scope"),
        ("R06", "Lexical scoping: no unbound variables", "scope"),
        (
            "R07",
            "Bidirectional typing and literal range validation",
            "types",
        ),
        ("R08", "Operator typing and checked arithmetic", "types"),
        ("R09", "If/ret/Never unification", "types"),
        ("R10", "Contract bool typing and purity", "contracts"),
        ("R11", "Example arity/order/literal validation", "contracts"),
        ("R12", "Capability declaration whitelist", "capabilities"),
        ("R13", "Capability lattice enforcement", "capabilities"),
        (
            "R14",
            "Loop purity, non-nesting and bounded max_steps",
            "control",
        ),
        ("R15", "Acyclic call graph (recursion forbidden)", "control"),
        (
            "R16",
            "Cross-module import path and export isolation",
            "modules",
        ),
        (
            "R17",
            "Safe Rust emission (#![forbid(unsafe_code)])",
            "codegen",
        ),
        ("R18", "I/O taint control and sandbox memory quotas", "io"),
        ("R19", "Fuel metering and max_call_depth guard", "runtime"),
        (
            "R20",
            "Deterministic diagnostics and manifest integrity",
            "integrity",
        ),
        (
            "R21",
            "Zero external crates and source line budgets",
            "integrity",
        ),
        (
            "R22",
            "Deterministic complete output without placeholders",
            "integrity",
        ),
        (
            "R23",
            "Array shape and limits: 1-D scalar (arr T N), 1..=1024",
            "arrays",
        ),
        (
            "R24",
            "Total array/bytes operations and expected-type inference",
            "arrays",
        ),
        (
            "R25",
            "Coarse container taint containment (array/bytes/len)",
            "taint",
        ),
        (
            "R26",
            "Bounded fuel for array/bytes/map/filter/fold operations",
            "runtime",
        ),
        (
            "R27",
            "Static inline memory and 65536-byte sw-gb stack budget",
            "memory",
        ),
        (
            "R28",
            "S&W GB profile contract (cap none, contracts, no panic/alloc)",
            "profile",
        ),
    ];
    specs
        .iter()
        .map(|(id, title, cat)| {
            let (status, evidence): (&'static str, String) = if !ok {
                (
                    "blocked",
                    format!("compilation produced {} diagnostic(s)", diagnostics),
                )
            } else {
                match *id {
                    "R17" => match code {
                        Some(c)
                            if c.starts_with("#![forbid(unsafe_code)]")
                                || c.starts_with("#![no_std]\n#![forbid(unsafe_code)]") =>
                        {
                            (
                                "pass",
                                format!(
                                    "generated profile={} Rust artifact has safe-code header ({} bytes)",
                                    profile.as_str(),
                                    c.len()
                                ),
                            )
                        }
                        Some(c) if c.starts_with("# Generated by Prism-IR") => (
                            "not_evaluated",
                            "Python target artifact does not claim the Rust #![forbid(unsafe_code)] header".into(),
                        ),
                        Some(_) => (
                            "fail",
                            "generated artifact lacks the expected safe-code header".into(),
                        ),
                        None => (
                            "not_evaluated",
                            "check does not generate code; build/explain evaluates the artifact"
                                .into(),
                        ),
                    },
                    "R18" => (
                        "not_evaluated",
                        "taint analysis passed; generated-runtime sandbox quota parity is not established by this check".into(),
                    ),
                    "R19" => match code {
                        Some(c)
                            if c.contains("depth >= 64")
                                && (c.contains("prism_charge(")
                                    || c.contains("_prism_fuel_charge(")) =>
                        {
                            (
                                "pass",
                                format!(
                                    "generated artifact has fuel charging and depth >= 64 guard ({} function(s))",
                                    functions
                                ),
                            )
                        }
                        Some(_) => (
                            "fail",
                            "generated artifact lacks fuel charging or depth >= 64 guard".into(),
                        ),
                        None => (
                            "not_evaluated",
                            "fuel emission is evaluated from the generated artifact".into(),
                        ),
                    },
                    "R20" => match manifest {
                        Some(m) if has_hex_hash(m, "source_sha256") && has_hex_hash(m, "code_sha256") => (
                            "pass",
                            "manifest contains valid 64-hex source and generated-code SHA-256 hashes"
                                .into(),
                        ),
                        Some(_) => (
                            "fail",
                            "manifest is missing valid source or generated-code SHA-256 hashes".into(),
                        ),
                        None => (
                            "not_evaluated",
                            "manifest integrity is evaluated from the generated manifest".into(),
                        ),
                    },
                    "R21" => (
                        "not_evaluated",
                        "dependency and source line-budget checks run in repository verification, not compilation".into(),
                    ),
                    "R22" => match (code, manifest) {
                        (Some(c), Some(m))
                            if !c.contains("todo!(")
                                && !c.contains("unimplemented!(")
                                && !c.contains("PLACEHOLDER")
                                && !m.contains("PLACEHOLDER")
                                && !m.contains("todo!(") =>
                        {
                            (
                                "pass",
                                format!(
                                    "complete artifact without placeholders: code ({} bytes), manifest ({} bytes), {} module(s), {} function(s), {} test(s)",
                                    c.len(),
                                    m.len(),
                                    modules,
                                    functions,
                                    tests
                                ),
                            )
                        }
                        (Some(_), Some(_)) => (
                            "fail",
                            "generated code or manifest contains placeholder markers".into(),
                        ),
                        _ => (
                            "not_evaluated",
                            "complete-output check requires generated code and manifest".into(),
                        ),
                    },
                    "R28" if !profile.is_sw_gb() => (
                        "not_evaluated",
                        format!(
                            "profile={} does not claim the sw-gb contract",
                            profile.as_str()
                        ),
                    ),
                    "R11" => (
                        "pass",
                        format!(
                            "{} example test(s) validated for exact parameters and literal values",
                            tests
                        ),
                    ),
                    "R16" => (
                        "pass",
                        format!("{} module(s) merged with import/export checks", modules),
                    ),
                    _ => (
                        "pass",
                        format!(
                            "profile={} check passed for {} module(s), {} function(s), {} test(s)",
                            profile.as_str(),
                            modules,
                            functions,
                            tests
                        ),
                    ),
                }
            };
            rule(id, title, cat, status, evidence)
        })
        .collect()
}
