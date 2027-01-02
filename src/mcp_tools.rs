//! Implementation of the two Prism MCP tools: `prism_run` and `prism_inspect_map`.

use std::fs;
use std::path::PathBuf;

use crate::diagnostics::{DiagMode, Diagnostic};
use crate::mcp_exec;
use crate::mcp_json::{self, arr, b, n, obj, s, Json};
use crate::mcp_run_exec::execute_run;
use crate::Backend;

pub const COMPACT_RULES: &str = "1. For every *_report function, every (example ...) MUST pass the EXACT expected_report path from the task prompt as the path argument (e.g. (path \"reports/drone_battery_1001.txt\")), never template/generic paths such as reports/r1_p.out or out/reports/....\n2. For every *_report function, choose (example ...) input arguments so the required target report status/text from the task fires (e.g. ESCALATE/OK/Progress:); at least one example must write the exact expected path with the exact required text.\n3. Never wrap integer arguments in (to-f64 ...) when calling i64 helpers such as percent_i64 / ratio_scale / math_fn_pct; pass matching i64 expressions. Import catalog helpers with exact syntax (use \"lib\" (name as alias)) and unique aliases, then call the alias (never the library name).";

pub struct ToolContext {
    pub sandbox_root: PathBuf,
    pub sandbox_id: crate::fs_identity::FileId,
    pub python: (String, Vec<String>),
    pub default_lib: String,
    pub exec_tools: Option<crate::exec_guard::ToolConfig>,
}

pub struct ToolOutcome {
    pub is_error: bool,
    pub text: String,
    pub structured: Json,
}

pub(crate) fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

fn diag_json(d: &Diagnostic) -> Json {
    obj(vec![
        ("code", s(&d.code)),
        ("node", s(&trunc(&d.node, 160))),
        ("line", n(d.line as i64)),
        ("col", n(d.col as i64)),
        ("message", s(&trunc(&d.message, 900))),
        ("hint", s(&trunc(&d.hint, 600))),
    ])
}

pub(crate) fn error_outcome(stage: &str, errors: &[Diagnostic]) -> ToolOutcome {
    let structured = crate::mcp_hints::attach_diag_hint(
        obj(vec![
            ("ok", b(false)),
            ("status", s("error")),
            ("stage", s(stage)),
            ("errors", arr(errors.iter().map(diag_json).collect())),
            ("repair_rules", s(COMPACT_RULES)),
        ]),
        errors,
    );
    ToolOutcome {
        is_error: true,
        text: mcp_json::to_string(&structured),
        structured,
    }
}

pub(crate) fn simple_error(stage: &str, code: &str, message: &str, hint: &str) -> ToolOutcome {
    let structured = crate::mcp_hints::attach_code_hint(
        obj(vec![
            ("ok", b(false)),
            ("status", s("error")),
            ("stage", s(stage)),
            (
                "errors",
                arr(vec![obj(vec![
                    ("code", s(code)),
                    ("node", s("mcp")),
                    ("line", n(1)),
                    ("col", n(1)),
                    ("message", s(&trunc(message, 900))),
                    ("hint", s(hint)),
                ])]),
            ),
            ("repair_rules", s(COMPACT_RULES)),
        ]),
        code,
    );
    ToolOutcome {
        is_error: true,
        text: mcp_json::to_string(&structured),
        structured,
    }
}

pub(crate) fn get_code(args: &Json) -> Result<String, String> {
    match args.get("code") {
        Some(Json::Str(v)) if !v.trim().is_empty() => Ok(v.clone()),
        Some(Json::Str(_)) => Err("argument 'code' must be a non-empty string".into()),
        Some(_) => Err("argument 'code' must be a string".into()),
        None => Err("missing required argument 'code'".into()),
    }
}

pub(crate) fn optional_str(args: &Json, key: &str, default: &str) -> Result<String, String> {
    match args.get(key) {
        None => Ok(default.to_string()),
        Some(Json::Str(v)) => Ok(v.clone()),
        Some(_) => Err(format!("argument '{}' must be a string", key)),
    }
}

pub(crate) fn check_keys(args: &Json, allowed: &[&str]) -> Result<(), String> {
    if let Json::Obj(items) = args {
        for (k, _) in items {
            if !allowed.contains(&k.as_str()) {
                return Err(format!("unknown argument '{}'", k));
            }
        }
        Ok(())
    } else {
        Err("arguments must be a JSON object".into())
    }
}

impl ToolContext {
    /// Re-verify that the sandbox root is still the same validated directory object.
    pub fn verify_sandbox(&self) -> Result<(), Diagnostic> {
        crate::sandbox_guard::verify_sandbox_identity(&self.sandbox_root, &self.sandbox_id)
    }
}

pub(crate) fn explain_summary(report: &crate::explain::ExplainReport) -> Json {
    let static_n = report.contracts.iter().filter(|c| c.static_proven).count();
    let runtime_n = report.contracts.len().saturating_sub(static_n);
    let passed = report.rules.iter().filter(|r| r.status == "pass").count();
    let caps = report
        .capabilities
        .iter()
        .map(|c| {
            obj(vec![
                ("module", s(&c.module)),
                ("function", s(&c.function)),
                ("cap", s(&c.declared)),
                ("allowed_io", s(&c.allowed_io)),
                ("actual_io", s(&c.actual_io)),
            ])
        })
        .collect();
    let contracts = report
        .contracts
        .iter()
        .map(|c| {
            obj(vec![
                ("module", s(&c.module)),
                ("function", s(&c.function)),
                ("kind", s(&c.kind)),
                ("expr", s(&trunc(&c.expr, 240))),
                ("status", s(&c.status)),
                ("line", n(c.line as i64)),
                ("col", n(c.col as i64)),
            ])
        })
        .collect();
    obj(vec![
        ("modules", n(report.modules as i64)),
        ("functions", n(report.functions as i64)),
        ("tests", n(report.tests as i64)),
        ("rules_total", n(report.rules.len() as i64)),
        ("rules_passed", n(passed as i64)),
        ("static_contracts", n(static_n as i64)),
        ("runtime_contracts", n(runtime_n as i64)),
        ("capabilities", arr(caps)),
        ("contracts", arr(contracts)),
        ("source_sha256", s(&report.source_sha256)),
    ])
}

fn get_run_source(ctx: &ToolContext, args: &Json) -> Result<Result<String, Diagnostic>, String> {
    let present = |key: &str| args.get(key).is_some();
    match (present("code"), present("file")) {
        (true, true) => Err("provide either 'code' or 'file', not both".into()),
        (false, false) => Err("missing required argument 'code' or 'file'".into()),
        (true, false) => get_code(args).map(Ok),
        (false, true) => match args.get("file") {
            Some(Json::Str(v)) if !v.trim().is_empty() => {
                Ok(crate::shell_fs::read_sandbox_source(&ctx.sandbox_root, v))
            }
            Some(Json::Str(_)) => Err("argument 'file' must be a non-empty string".into()),
            _ => Err("argument 'file' must be a string".into()),
        },
    }
}

pub fn tool_run(ctx: &ToolContext, args: &Json) -> Result<ToolOutcome, String> {
    if let Err(d) = ctx.verify_sandbox() {
        return Ok(error_outcome("sandbox", &[d]));
    }
    check_keys(args, &["code", "file", "target", "lib_dir", "profile"])?;
    let code = match get_run_source(ctx, args) {
        Ok(Ok(code)) => code,
        Ok(Err(d)) => return Ok(error_outcome("file", &[d])),
        Err(msg) => return Err(msg),
    };
    let profile_s = optional_str(args, "profile", "v09")?;
    let Some(profile) = crate::v10::profile::Profile::parse(&profile_s) else {
        return Err("argument 'profile' must be 'v09', 'v10', or 'sw-gb'".into());
    };
    let default_target = if profile.is_sw_gb() { "rust" } else { "python" };
    let target = optional_str(args, "target", default_target)?;
    let lib_input = optional_str(args, "lib_dir", &ctx.default_lib)?;
    let explicit_lib = args.get("lib_dir").is_some();
    let lib = match mcp_exec::resolve_lib_dir_checked(
        &lib_input,
        &ctx.sandbox_root,
        &ctx.default_lib,
        explicit_lib,
    ) {
        Ok(dir) => dir,
        Err(d) => return Ok(error_outcome("lib_dir", &[d])),
    };
    if !profile.is_v09() {
        return crate::mcp_v10_tools::run_v10(ctx, profile, &code, &target, lib.as_deref());
    }
    let backend = match target.as_str() {
        "python" => Backend::Python,
        "rust" => Backend::Rust,
        _ => return Err("argument 'target' must be 'python' or 'rust'".into()),
    };
    if let Err(errors) = crate::check_source_with_mode(&code, lib.as_deref(), DiagMode::Compact) {
        return Ok(error_outcome("check", &errors));
    }
    let report = crate::explain::explain_source_with_mode(&code, lib.as_deref(), DiagMode::Compact);
    if !report.ok {
        return Ok(error_outcome("explain", &report.diagnostics));
    }
    let explain = explain_summary(&report);
    let compiled = match crate::compile_source_with_target(
        &code,
        lib.as_deref(),
        DiagMode::Compact,
        backend,
    ) {
        Ok(c) => c,
        Err(errors) => return Ok(error_outcome("build", &errors)),
    };
    let workdir = match mcp_exec::create_workdir(&ctx.sandbox_root) {
        Ok(d) => d,
        Err(e) => {
            return Ok(simple_error(
                "build",
                "E_IO",
                &e,
                "Check that the sandbox directory is writable.",
            ))
        }
    };
    let file_name = if backend == Backend::Python {
        "main.py"
    } else {
        "main.rs"
    };
    let out_path = workdir.join(file_name);
    if let Err(e) = fs::write(&out_path, compiled.rust.as_bytes()) {
        mcp_exec::cleanup_workdir(&workdir);
        return Ok(simple_error(
            "build",
            "E_IO",
            &format!("cannot write generated source: {}", e),
            "Check sandbox permissions.",
        ));
    }
    let exec_res = execute_run(backend.as_str(), &out_path, &workdir, ctx);
    mcp_exec::cleanup_workdir(&workdir);
    let exec = exec_res?;
    if exec.is_error {
        return Ok(exec);
    }
    let run_obj = exec.structured;
    let structured = obj(vec![
        ("ok", b(true)),
        ("status", s("ok")),
        ("target", s(backend.as_str())),
        ("stage", s("done")),
        ("explain", explain),
        ("run", run_obj),
    ]);
    let text = mcp_json::to_string(&structured);
    Ok(ToolOutcome {
        is_error: false,
        text,
        structured,
    })
}
