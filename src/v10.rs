//! Prism-IR v1.0 (v10 and sw-gb profiles) implementation.

#[path = "v10_ast.rs"]
pub mod ast;
#[path = "v10_cg.rs"]
pub mod cg;
#[path = "v10_check.rs"]
pub mod check;
#[path = "v10_cli.rs"]
pub mod cli;
#[path = "v10_gbnf.rs"]
pub mod gbnf;
#[path = "v10_lex.rs"]
pub mod lex;
#[path = "v10_lib.rs"]
mod lib;
#[path = "v10_lib_util.rs"]
mod lib_util;
#[path = "v10_loopcheck.rs"]
mod loopcheck;
#[path = "v10_merge.rs"]
mod merge;
#[path = "v10_names.rs"]
mod names;
#[path = "v10_parse.rs"]
pub mod parse;
#[path = "v10_profile.rs"]
pub mod profile;
#[path = "v10_rules.rs"]
mod rules;
#[path = "v10_stack.rs"]
pub(crate) mod stack;
#[path = "v10_taint.rs"]
pub(crate) mod taint;

pub use profile::Profile;
