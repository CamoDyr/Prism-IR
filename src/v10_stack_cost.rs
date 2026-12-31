//! Per-expression stack cost and call-edge extraction for R27.

use std::collections::HashSet;

use crate::v10::ast::*;

fn runtime_extra(e: &VExpr) -> usize {
    match &e.kind {
        VExprKind::Map(_, _) | VExprKind::Filter(_, _) => {
            let n = match &e.ty {
                Some(Ty::Arr(_, _)) => e.ty.as_ref().map(|t| t.size_bytes()).unwrap_or(0),
                _ => 0,
            };
            n.saturating_mul(3).saturating_add(192)
        }
        VExprKind::Fold(_, _, a) => {
            let n = a.ty.as_ref().map(|t| t.size_bytes()).unwrap_or(0);
            n.saturating_mul(2).saturating_add(192)
        }
        VExprKind::SetOr(_, _, _) => {
            let n = e.ty.as_ref().map(|t| t.size_bytes()).unwrap_or(0);
            n.saturating_mul(2).saturating_add(192)
        }
        _ => 0,
    }
}

pub(super) fn expr_temps(e: &VExpr, params: &HashSet<String>) -> usize {
    let skip_param_copy = matches!(&e.kind, VExprKind::Ident(name) if params.contains(name));
    let mut total = if skip_param_copy {
        0
    } else {
        match &e.ty {
            Some(Ty::Arr(_, _)) | Some(Ty::Bytes { .. }) => {
                e.ty.as_ref().map(|t| t.size_bytes()).unwrap_or(0)
            }
            _ => 0,
        }
    };
    total = total.saturating_add(runtime_extra(e));
    match &e.kind {
        VExprKind::Let(bs, body) => {
            for b in bs {
                total = total.saturating_add(expr_temps(&b.init, params));
            }
            total = total.saturating_add(expr_temps(body, params));
        }
        VExprKind::If(c, t, el) => {
            total = total
                .saturating_add(expr_temps(c, params))
                .saturating_add(expr_temps(t, params))
                .saturating_add(expr_temps(el, params));
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => total = total.saturating_add(expr_temps(x, params)),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            total = total
                .saturating_add(expr_temps(a, params))
                .saturating_add(expr_temps(b, params));
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            total = total
                .saturating_add(expr_temps(a, params))
                .saturating_add(expr_temps(b, params))
                .saturating_add(expr_temps(c, params));
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                total = total.saturating_add(expr_temps(a, params));
            }
        }
        VExprKind::Fold(_, init, arr) => {
            total = total
                .saturating_add(expr_temps(init, params))
                .saturating_add(expr_temps(arr, params));
        }
        VExprKind::Loop(l) => {
            total = total
                .saturating_add(expr_temps(&l.start, params))
                .saturating_add(expr_temps(&l.end, params))
                .saturating_add(expr_temps(&l.init, params))
                .saturating_add(expr_temps(&l.step, params));
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
    total
}

pub(super) fn count_locals(e: &VExpr, total: &mut usize) {
    match &e.kind {
        VExprKind::Let(bs, body) => {
            for b in bs {
                *total = total.saturating_add(b.ty.size_bytes());
                count_locals(&b.init, total);
            }
            count_locals(body, total);
        }
        VExprKind::If(c, t, el) => {
            count_locals(c, total);
            count_locals(t, total);
            count_locals(el, total);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => count_locals(x, total),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            count_locals(a, total);
            count_locals(b, total);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            count_locals(a, total);
            count_locals(b, total);
            count_locals(c, total);
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                count_locals(a, total);
            }
        }
        VExprKind::Fold(_, init, arr) => {
            count_locals(init, total);
            count_locals(arr, total);
        }
        VExprKind::Loop(l) => {
            *total = total
                .saturating_add(l.acc_ty.size_bytes())
                .saturating_add(l.index_ty.size_bytes().max(8));
            count_locals(&l.start, total);
            count_locals(&l.end, total);
            count_locals(&l.init, total);
            count_locals(&l.step, total);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

pub(super) fn edges_of(e: &VExpr, local: &HashSet<String>, out: &mut Vec<String>) {
    match &e.kind {
        VExprKind::Call(name, args) => {
            if local.contains(name) {
                out.push(name.clone());
            }
            for a in args {
                edges_of(a, local, out);
            }
        }
        VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
            if local.contains(cb) {
                out.push(cb.clone());
            }
            edges_of(a, local, out);
        }
        VExprKind::Fold(cb, init, a) => {
            if local.contains(cb) {
                out.push(cb.clone());
            }
            edges_of(init, local, out);
            edges_of(a, local, out);
        }
        VExprKind::Let(bs, body) => {
            for b in bs {
                edges_of(&b.init, local, out);
            }
            edges_of(body, local, out);
        }
        VExprKind::If(c, t, el) => {
            edges_of(c, local, out);
            edges_of(t, local, out);
            edges_of(el, local, out);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => edges_of(x, local, out),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            edges_of(a, local, out);
            edges_of(b, local, out);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            edges_of(a, local, out);
            edges_of(b, local, out);
            edges_of(c, local, out);
        }
        VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                edges_of(a, local, out);
            }
        }
        VExprKind::Loop(l) => {
            edges_of(&l.start, local, out);
            edges_of(&l.end, local, out);
            edges_of(&l.init, local, out);
            edges_of(&l.step, local, out);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}
