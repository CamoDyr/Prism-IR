//! AST call/callback rewriting for merged LEL v1.0 modules.

use std::collections::HashMap;

use crate::v10::ast::*;

pub fn rewrite_expr(e: &mut VExpr, map: &HashMap<String, String>) {
    match &mut e.kind {
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
        VExprKind::Let(binds, body) => {
            for b in binds {
                rewrite_expr(&mut b.init, map);
            }
            rewrite_expr(body, map);
        }
        VExprKind::If(c, t, el) => {
            rewrite_expr(c, map);
            rewrite_expr(t, map);
            rewrite_expr(el, map);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => rewrite_expr(x, map),
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        VExprKind::Call(name, args) => {
            if let Some(new) = map.get(name) {
                *name = new.clone();
            }
            for a in args {
                rewrite_expr(a, map);
            }
        }
        VExprKind::Loop(l) => {
            rewrite_expr(&mut l.start, map);
            rewrite_expr(&mut l.end, map);
            rewrite_expr(&mut l.init, map);
            rewrite_expr(&mut l.step, map);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
            rewrite_expr(c, map);
        }
        VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
            for a in elems {
                rewrite_expr(a, map);
            }
        }
        VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
            if let Some(new) = map.get(cb) {
                *cb = new.clone();
            }
            rewrite_expr(a, map);
        }
        VExprKind::Fold(cb, init, a) => {
            if let Some(new) = map.get(cb) {
                *cb = new.clone();
            }
            rewrite_expr(init, map);
            rewrite_expr(a, map);
        }
    }
}

pub fn rewrite_func(f: &mut VFunc, map: &HashMap<String, String>, rename_self: bool) {
    if rename_self {
        if let Some(new) = map.get(&f.name) {
            f.name = new.clone();
        }
    }
    for c in &mut f.pres {
        rewrite_expr(&mut c.expr, map);
    }
    for c in &mut f.posts {
        rewrite_expr(&mut c.expr, map);
    }
    for ex in &mut f.examples {
        for (_, v) in &mut ex.args {
            rewrite_expr(v, map);
        }
        rewrite_expr(&mut ex.expected, map);
    }
    rewrite_expr(&mut f.body, map);
}

fn collect_expr_refs(e: &VExpr, out: &mut Vec<String>) {
    match &e.kind {
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
        VExprKind::Let(binds, body) => {
            for b in binds {
                collect_expr_refs(&b.init, out);
            }
            collect_expr_refs(body, out);
        }
        VExprKind::If(c, t, el) => {
            collect_expr_refs(c, out);
            collect_expr_refs(t, out);
            collect_expr_refs(el, out);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x) => collect_expr_refs(x, out),
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            collect_expr_refs(a, out);
            collect_expr_refs(b, out);
        }
        VExprKind::Call(name, args) => {
            out.push(name.clone());
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        VExprKind::Loop(l) => {
            collect_expr_refs(&l.start, out);
            collect_expr_refs(&l.end, out);
            collect_expr_refs(&l.init, out);
            collect_expr_refs(&l.step, out);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            collect_expr_refs(a, out);
            collect_expr_refs(b, out);
            collect_expr_refs(c, out);
        }
        VExprKind::Array(elems) | VExprKind::ArrayCap(_, elems) => {
            for a in elems {
                collect_expr_refs(a, out);
            }
        }
        VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
            out.push(cb.clone());
            collect_expr_refs(a, out);
        }
        VExprKind::Fold(cb, init, a) => {
            out.push(cb.clone());
            collect_expr_refs(init, out);
            collect_expr_refs(a, out);
        }
    }
}

pub fn collect_func_refs(f: &VFunc, out: &mut Vec<String>) {
    collect_expr_refs(&f.body, out);
    for c in &f.pres {
        collect_expr_refs(&c.expr, out);
    }
    for c in &f.posts {
        collect_expr_refs(&c.expr, out);
    }
    for ex in &f.examples {
        for (_, v) in &ex.args {
            collect_expr_refs(v, out);
        }
        collect_expr_refs(&ex.expected, out);
    }
}
