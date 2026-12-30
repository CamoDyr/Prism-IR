//! Deterministic R01..R28 trace for v10 and sw-gb profiles.

use crate::rules::RuleTrace;
use crate::v10::profile::Profile;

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
    functions: usize,
    tests: usize,
) -> Vec<RuleTrace> {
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
    let status = if ok { "pass" } else { "blocked" };
    specs
        .iter()
        .map(|(id, title, cat)| {
            let evidence = if ok {
                match *id {
                    "R23" | "R24" | "R25" | "R26" | "R27" | "R28" => format!(
                        "profile={} checks passed for {} function(s), {} test(s)",
                        profile.as_str(),
                        functions,
                        tests
                    ),
                    _ => format!(
                        "profile={} compatible v0.9/v1.0 check passed",
                        profile.as_str()
                    ),
                }
            } else {
                format!("compilation produced {} diagnostic(s)", diagnostics)
            };
            rule(id, title, cat, status, evidence)
        })
        .collect()
}
