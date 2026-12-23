//! Deterministic Rust generation for a main module plus isolated LEL library modules.

use crate::ast::Module;
use crate::codegen_fs;
use crate::codegen_rust::{emit_fn, emit_tests};
use crate::lel::Program;

const HEADER: &str = "#![forbid(unsafe_code)]\n#![allow(unused_variables, non_snake_case, unused_comparisons, unreachable_code, dead_code)]\n";

fn emit_tests_block(module: &Module, out: &mut String) {
    out.push_str("\n#[cfg(test)]\nmod tests {\n    use super::*;\n");
    for f in &module.functions {
        out.push('\n');
        emit_tests(f, out);
    }
    out.push_str("}\n");
}

pub fn generate_program(program: &Program) -> String {
    let mut usage = codegen_fs::module_fs_usage(&program.main);
    for l in &program.libs {
        usage.merge(codegen_fs::module_fs_usage(&l.module));
    }
    let mut out = String::from(HEADER);
    if usage.any() {
        out.push_str(&codegen_fs::generate_helpers(usage));
    }
    for l in &program.libs {
        out.push_str(&format!("\nmod {} {{\n", l.name));
        for f in &l.module.functions {
            out.push('\n');
            emit_fn(f, &mut out);
        }
        emit_tests_block(&l.module, &mut out);
        out.push_str("}\n");
    }
    for f in &program.main.functions {
        out.push('\n');
        emit_fn(f, &mut out);
    }
    emit_tests_block(&program.main, &mut out);
    out
}
