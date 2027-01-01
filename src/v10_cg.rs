//! v1.0 code generation entry points and shared runtime helpers.

#[path = "v10_cg_fs_usage.rs"]
pub mod fs_usage;
#[path = "v10_cg_ident.rs"]
pub mod ident;
#[path = "v10_cg_py.rs"]
pub mod py;
#[path = "v10_cg_pyrt.rs"]
pub mod pyrt;
#[path = "v10_cg_rexpr.rs"]
pub mod rexpr;
#[path = "v10_cg_rloop.rs"]
mod rloop;
#[path = "v10_cg_runtime.rs"]
pub mod runtime;
#[path = "v10_cg_runtime_cast.rs"]
pub mod runtime_cast;
#[path = "v10_cg_runtime_std.rs"]
pub mod runtime_std;
#[path = "v10_cg_rust.rs"]
pub mod rust;
#[path = "v10_cg_util.rs"]
pub mod util;
