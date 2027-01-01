//! Detect which filesystem forms a v1.0 module uses, so the Rust backend
//! emits only the sandbox helpers the module actually needs.

use crate::codegen_fs::FsUsage;
use crate::v10::ast::{VExpr, VExprKind, VModule};

pub fn module_fs_usage(module: &VModule) -> FsUsage {
    let mut usage = FsUsage::default();
    for f in &module.functions {
        for contract in f.pres.iter().chain(&f.posts) {
            expr_usage(&contract.expr, &mut usage);
        }
        expr_usage(&f.body, &mut usage);
    }
    usage
}

fn expr_usage(e: &VExpr, usage: &mut FsUsage) {
    match &e.kind {
        VExprKind::ReadFile(x) => {
            usage.read = true;
            expr_usage(x, usage);
        }
        VExprKind::FileExists(x) => {
            usage.exists = true;
            expr_usage(x, usage);
        }
        VExprKind::WriteFile(a, b) => {
            usage.write = true;
            expr_usage(a, usage);
            expr_usage(b, usage);
        }
        VExprKind::AppendFile(a, b) => {
            usage.append = true;
            expr_usage(a, usage);
            expr_usage(b, usage);
        }
        VExprKind::Let(binds, body) => {
            for bind in binds {
                expr_usage(&bind.init, usage);
            }
            expr_usage(body, usage);
        }
        VExprKind::If(c, t, el) => {
            expr_usage(c, usage);
            expr_usage(t, usage);
            expr_usage(el, usage);
        }
        VExprKind::Bin(_, l, r) => {
            expr_usage(l, usage);
            expr_usage(r, usage);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => expr_usage(x, usage),
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for arg in args {
                expr_usage(arg, usage);
            }
        }
        VExprKind::Loop(l) => {
            expr_usage(&l.start, usage);
            expr_usage(&l.end, usage);
            expr_usage(&l.init, usage);
            expr_usage(&l.step, usage);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            expr_usage(a, usage);
            expr_usage(b, usage);
            expr_usage(c, usage);
        }
        VExprKind::Map(_, a) | VExprKind::Filter(_, a) => expr_usage(a, usage),
        VExprKind::Fold(_, init, a) => {
            expr_usage(init, usage);
            expr_usage(a, usage);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}
