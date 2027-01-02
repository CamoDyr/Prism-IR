//! Prism-IR v0.4 compiler library with LEL (Library Embedding Layer).

pub mod ast;
pub mod ast_impl;
pub mod backup;
pub mod calls;
pub mod catalog;
pub mod cli_support;
mod codegen_arith;
pub mod codegen_fs;
mod codegen_fs_ops_runtime;
mod codegen_fs_runtime;
pub mod codegen_program;
mod codegen_py_fs_runtime;
mod codegen_py_runtime;
mod codegen_python;
mod codegen_python_util;
mod codegen_runtime;
pub mod codegen_rust;
mod codegen_test_order;
pub mod diagnostics;
pub mod exec_config;
pub mod exec_guard;
pub mod exec_run;
pub mod explain;
mod explain_bounds;
pub mod explain_cli;
mod explain_render;
pub mod fs_identity;
pub mod gbnf;
pub mod lel;
pub mod lexer;
pub mod literals;
pub mod loop_check;
pub mod mcp_cli;
pub mod mcp_exec;
pub mod mcp_exec_tool;
pub mod mcp_hints;
pub mod mcp_json;
mod mcp_json_ser;
pub mod mcp_map_tool;
pub mod mcp_policy;
mod mcp_policy_args;
pub mod mcp_rpc;
pub mod mcp_run_exec;
pub mod mcp_sandbox;
pub mod mcp_schema;
pub mod mcp_server;
pub mod mcp_tools;
pub mod mcp_undo_tool;
pub mod mcp_v10_tools;
pub mod parser;
mod process_guard;
mod proof;
mod rules;
pub mod sandbox_guard;
pub mod security;
pub mod sha256;
pub mod shell_cli;
pub mod shell_exec;
pub mod shell_fs;
pub mod shell_gbnf;
pub mod shell_ops;
pub mod shell_parse;
pub mod shell_path;
pub mod shell_state;
pub mod shell_undo;
mod taint;
pub mod types;
pub mod v10;
pub mod vibemap;
pub mod vibemap_cli;
mod vibemap_html;
mod vibemap_js;
mod vibemap_legacy;
pub mod vibemap_metrics;
mod vibemap_render;
pub mod vibemap_report_cli;
mod vibemap_text;
mod vibemap_v10;
mod vibemap_v10_walk;

mod lel_check;
mod lel_loader;
mod lel_path;
mod lel_rewrite;
mod lib_hints;
mod lib_index;
mod manifest;

use std::path::Path;

use ast::Module;
use diagnostics::{DiagMode, Diagnostic};

pub const COMPILER_VERSION: &str = "1.0.0";
pub const PRODUCT_VERSION: &str = "1.0.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Backend {
    #[default]
    Rust,
    Python,
}

impl Backend {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "rust" => Some(Backend::Rust),
            "python" => Some(Backend::Python),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Rust => "rust",
            Backend::Python => "python",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub rust: String,
    pub manifest: String,
    pub functions: usize,
    pub test_count: usize,
}

fn internal_diag(msg: String) -> Vec<Diagnostic> {
    vec![Diagnostic::new(
        "E_INTERNAL",
        "compiler",
        1,
        1,
        msg,
        "Report this input as a compiler bug.",
    )]
}

pub fn compile_source(src: &str) -> Result<Compiled, Vec<Diagnostic>> {
    compile_with_options(src, None, DiagMode::Full, Backend::Rust)
}

pub fn compile_source_with_lib_dir(src: &str, lib_dir: &Path) -> Result<Compiled, Vec<Diagnostic>> {
    compile_with_options(src, Some(lib_dir), DiagMode::Full, Backend::Rust)
}

/// Compile with an optional library directory and an explicit diagnostic hint style.
pub fn compile_source_with_mode(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<Compiled, Vec<Diagnostic>> {
    compile_with_options(src, lib_dir, mode, Backend::Rust)
}

/// Compile with an explicit target backend (`rust` default or `python`).
pub fn compile_source_with_target(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
    target: Backend,
) -> Result<Compiled, Vec<Diagnostic>> {
    compile_with_options(src, lib_dir, mode, target)
}

fn compile_with_options(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
    target: Backend,
) -> Result<Compiled, Vec<Diagnostic>> {
    let lib_dir = lib_dir.map(|p| p.to_path_buf());
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new().stack_size(16 * 1024 * 1024);
        match builder.spawn_scoped(scope, || {
            compile_inner(src, lib_dir.as_deref(), mode, target)
        }) {
            Ok(handle) => match handle.join() {
                Ok(result) => result,
                Err(_) => Err(internal_diag(
                    "Compiler panicked while processing input".to_string(),
                )),
            },
            Err(e) => Err(internal_diag(format!(
                "Failed to start compiler worker thread: {}",
                e
            ))),
        }
    })
}

fn compile_inner(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
    target: Backend,
) -> Result<Compiled, Vec<Diagnostic>> {
    let lexed = lexer::lex(src);
    if !lexed.errors.is_empty() {
        let mut errs = lexed.errors;
        diagnostics::sort_diagnostics(&mut errs);
        return Err(errs);
    }
    let (module, mut diags) = parser::parse(&lexed.tokens);
    if !diags.is_empty() {
        diagnostics::sort_diagnostics(&mut diags);
        return Err(diags);
    }
    let mut program = lel::load_program(module, lib_dir, mode)?;
    lel_rewrite::rewrite_import_calls(&mut program.main);
    for lib in &mut program.libs {
        lel_rewrite::rewrite_import_calls(&mut lib.module);
    }
    let rust = match target {
        Backend::Rust => codegen_program::generate_program(&program),
        Backend::Python => codegen_python::generate_program(&program),
    };
    let manifest = manifest::build_manifest_with_target(
        src,
        &rust,
        &program.main,
        &program.libs,
        target.as_str(),
    );
    let functions = program.main.functions.len();
    let mut test_count = program
        .main
        .functions
        .iter()
        .map(|f| f.examples.len())
        .sum::<usize>();
    for lib in &program.libs {
        test_count += lib
            .module
            .functions
            .iter()
            .map(|f| f.examples.len())
            .sum::<usize>();
    }
    Ok(Compiled {
        rust,
        manifest,
        functions,
        test_count,
    })
}

pub fn check_source(src: &str) -> Result<usize, Vec<Diagnostic>> {
    compile_source(src).map(|c| c.functions)
}

pub fn check_source_with_lib_dir(src: &str, lib_dir: &Path) -> Result<usize, Vec<Diagnostic>> {
    compile_source_with_lib_dir(src, lib_dir).map(|c| c.functions)
}

/// Check with an optional library directory and an explicit diagnostic hint style.
pub fn check_source_with_mode(
    src: &str,
    lib_dir: Option<&Path>,
    mode: DiagMode,
) -> Result<usize, Vec<Diagnostic>> {
    compile_source_with_mode(src, lib_dir, mode).map(|c| c.functions)
}

pub fn build_manifest(source: &str, rust: &str, module: &Module) -> String {
    manifest::build_manifest(source, rust, module, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_accuracy_with_manifest_fields() {
        let src = r#"(fn accuracy ((hits u32) (total u32)) -> f64
  (cap none)
  (pre (> total 0))
  (post (and (>= result 0.0) (<= result 100.0)))
  (example (hits 50) (total 100) => 50.0)
  (example (hits 0) (total 10) => 0.0)
  (ret (* (/ (to-f64 hits) (to-f64 total)) 100.0)))
"#;
        let c = compile_source(src).expect("compiles");
        assert_eq!(c.functions, 1);
        assert_eq!(c.test_count, 2);
        assert!(c.rust.starts_with("#![forbid(unsafe_code)]\n"));
        assert!(c.manifest.contains("\"schema_version\":\"1.1\""));
        assert!(c.manifest.contains("\"compiler_version\":\"1.0.0\""));
        assert!(c
            .manifest
            .contains("\"params\":[\"hits:u32\",\"total:u32\"]"));
        assert!(c.manifest.contains("\"capability\":\"none\""));
        assert!(c.manifest.contains("\"test_count\":2"));
        assert!(c.manifest.contains("\"libraries\":[]"));
    }
}
