//! Prism-IR v0.4 compiler library with LEL (Library Embedding Layer).

pub mod ast;
pub mod ast_impl;
pub mod calls;
pub mod catalog;
pub mod codegen_fs;
mod codegen_fs_runtime;
pub mod codegen_program;
pub mod codegen_rust;
pub mod diagnostics;
pub mod gbnf;
pub mod lel;
pub mod lexer;
pub mod literals;
pub mod loop_check;
pub mod parser;
pub mod security;
pub mod sha256;
pub mod types;

mod lel_check;
mod lel_loader;
mod lel_path;
mod lel_rewrite;
mod manifest;

use std::path::Path;

use ast::Module;
use diagnostics::Diagnostic;

pub const COMPILER_VERSION: &str = "0.4.0";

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
    compile_with_options(src, None)
}

pub fn compile_source_with_lib_dir(src: &str, lib_dir: &Path) -> Result<Compiled, Vec<Diagnostic>> {
    compile_with_options(src, Some(lib_dir))
}

fn compile_with_options(src: &str, lib_dir: Option<&Path>) -> Result<Compiled, Vec<Diagnostic>> {
    let lib_dir = lib_dir.map(|p| p.to_path_buf());
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new().stack_size(16 * 1024 * 1024);
        match builder.spawn_scoped(scope, || compile_inner(src, lib_dir.as_deref())) {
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

fn compile_inner(src: &str, lib_dir: Option<&Path>) -> Result<Compiled, Vec<Diagnostic>> {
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
    let mut program = lel::load_program(module, lib_dir)?;
    lel_rewrite::rewrite_import_calls(&mut program.main);
    for lib in &mut program.libs {
        lel_rewrite::rewrite_import_calls(&mut lib.module);
    }
    let rust = codegen_program::generate_program(&program);
    let manifest = manifest::build_manifest(src, &rust, &program.main, &program.libs);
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
        assert!(c.manifest.contains("\"compiler_version\":\"0.4.0\""));
        assert!(c
            .manifest
            .contains("\"params\":[\"hits:u32\",\"total:u32\"]"));
        assert!(c.manifest.contains("\"capability\":\"none\""));
        assert!(c.manifest.contains("\"test_count\":2"));
        assert!(c.manifest.contains("\"libraries\":[]"));
    }
}
