//! Post-check rewriting of imported alias calls to crate-qualified Rust paths.

use std::collections::HashMap;

use crate::ast::*;

pub fn rewrite_import_calls(module: &mut Module) {
    if module.imports.is_empty() {
        return;
    }
    let map: HashMap<String, (String, String)> = module
        .imports
        .iter()
        .map(|b| (b.alias.clone(), (b.lib.clone(), b.name.clone())))
        .collect();
    for f in &mut module.functions {
        rewrite_expr(&mut f.body, &map);
    }
}

fn rewrite_expr(e: &mut Expr, map: &HashMap<String, (String, String)>) {
    match &mut e.kind {
        ExprKind::Call(c) => {
            if let Some((lib, orig)) = map.get(&c.name) {
                c.name = format!("crate::{}::{}", lib, orig);
            }
            for a in &mut c.args {
                rewrite_expr(a, map);
            }
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                rewrite_expr(&mut b.init, map);
            }
            rewrite_expr(body, map);
        }
        ExprKind::If(c, t, el) => {
            rewrite_expr(c, map);
            rewrite_expr(t, map);
            rewrite_expr(el, map);
        }
        ExprKind::Binary(_, l, r) => {
            rewrite_expr(l, map);
            rewrite_expr(r, map);
        }
        ExprKind::Not(x)
        | ExprKind::ToF64(x)
        | ExprKind::Ret(x)
        | ExprKind::ReadFile(x)
        | ExprKind::FileExists(x) => rewrite_expr(x, map),
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        ExprKind::Loop(l) => {
            rewrite_expr(&mut l.start, map);
            rewrite_expr(&mut l.end, map);
            rewrite_expr(&mut l.init, map);
            rewrite_expr(&mut l.step, map);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}
