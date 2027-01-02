//! AST walkers for v1.0 VibeMap (I/O forms, call sites, loops).

use std::collections::HashSet;

use crate::ast::BinOp;
use crate::v10::ast::*;

pub(crate) fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn collect_io(e: &VExpr, seen: &mut [bool; 4]) {
    let (mark, children): (Option<usize>, Vec<&VExpr>) = match &e.kind {
        VExprKind::ReadFile(x) => (Some(0), vec![x]),
        VExprKind::WriteFile(a, b) => (Some(1), vec![a, b]),
        VExprKind::AppendFile(a, b) => (Some(2), vec![a, b]),
        VExprKind::FileExists(x) => (Some(3), vec![x]),
        VExprKind::Let(bs, body) => (
            None,
            bs.iter().map(|b| &b.init).chain([body.as_ref()]).collect(),
        ),
        VExprKind::If(a, b, c) => (None, vec![a, b, c]),
        VExprKind::Bin(_, a, b) | VExprKind::Fold(_, a, b) => (None, vec![a, b]),
        VExprKind::Not(x)
        | VExprKind::Ret(x)
        | VExprKind::Cast(_, x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => (None, vec![x]),
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            (None, args.iter().collect())
        }
        VExprKind::Loop(l) => (None, vec![&l.start, &l.end, &l.init, &l.step]),
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            (None, vec![a, b, c])
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => (None, Vec::new()),
    };
    if let Some(i) = mark {
        seen[i] = true;
    }
    for child in children {
        collect_io(child, seen);
    }
}

pub(crate) fn io_forms(f: &VFunc) -> Vec<String> {
    let mut seen = [false; 4];
    collect_io(&f.body, &mut seen);
    seen.iter()
        .zip(["read-file", "write-file", "append-file", "file-exists"])
        .filter(|(used, _)| **used)
        .map(|(_, name)| name.to_string())
        .collect()
}

pub(crate) fn collect_calls(
    e: &VExpr,
    local: &HashSet<String>,
    out: &mut Vec<(String, usize, usize)>,
) {
    match &e.kind {
        VExprKind::Call(name, args) => {
            if local.contains(name) {
                out.push((name.clone(), e.line, e.col));
            }
            for a in args {
                collect_calls(a, local, out);
            }
        }
        VExprKind::Map(cb, a) | VExprKind::Filter(cb, a) => {
            if local.contains(cb) {
                out.push((cb.clone(), e.line, e.col));
            }
            collect_calls(a, local, out);
        }
        VExprKind::Fold(cb, init, a) => {
            if local.contains(cb) {
                out.push((cb.clone(), e.line, e.col));
            }
            collect_calls(init, local, out);
            collect_calls(a, local, out);
        }
        VExprKind::Let(bs, body) => {
            for b in bs {
                collect_calls(&b.init, local, out);
            }
            collect_calls(body, local, out);
        }
        VExprKind::If(c, t, el) => {
            collect_calls(c, local, out);
            collect_calls(t, local, out);
            collect_calls(el, local, out);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x) => collect_calls(x, local, out),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            collect_calls(a, local, out);
            collect_calls(b, local, out);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            collect_calls(a, local, out);
            collect_calls(b, local, out);
            collect_calls(c, local, out);
        }
        VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                collect_calls(a, local, out);
            }
        }
        VExprKind::Loop(l) => {
            collect_calls(&l.start, local, out);
            collect_calls(&l.end, local, out);
            collect_calls(&l.init, local, out);
            collect_calls(&l.step, local, out);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

pub(crate) fn has_loop(e: &VExpr) -> bool {
    match &e.kind {
        VExprKind::Loop(_) => true,
        VExprKind::Let(bs, body) => bs.iter().any(|b| has_loop(&b.init)) || has_loop(body),
        VExprKind::If(c, t, el) => has_loop(c) || has_loop(t) || has_loop(el),
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => has_loop(x),
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) | VExprKind::Bin(_, a, b) => {
            has_loop(a) || has_loop(b)
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            args.iter().any(has_loop)
        }
        VExprKind::Fold(_, init, a) => has_loop(init) || has_loop(a),
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            has_loop(a) || has_loop(b) || has_loop(c)
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => false,
    }
}

fn op_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::And => "and",
        BinOp::Or => "or",
    }
}

pub(crate) fn expr_string(e: &VExpr) -> String {
    match &e.kind {
        VExprKind::Lit(VLit::Number(n)) => n.clone(),
        VExprKind::Lit(VLit::Str(s)) => format!("{:?}", s),
        VExprKind::Lit(VLit::Bytes(b)) => {
            format!("b\"{}\"", b.iter().map(|x| *x as char).collect::<String>())
        }
        VExprKind::Lit(VLit::Bool(b)) => b.to_string(),
        VExprKind::Ident(n) => n.clone(),
        VExprKind::Let(bs, body) => {
            let binds = bs
                .iter()
                .map(|b| format!("({} {} {})", b.name, b.ty.label(), expr_string(&b.init)))
                .collect::<Vec<_>>()
                .join(" ");
            format!("(let ({}) {})", binds, expr_string(body))
        }
        VExprKind::If(c, t, el) => {
            format!(
                "(if {} {} {})",
                expr_string(c),
                expr_string(t),
                expr_string(el)
            )
        }
        VExprKind::Ret(x) => format!("(ret {})", expr_string(x)),
        VExprKind::Bin(op, a, b) => {
            format!("({} {} {})", op_str(*op), expr_string(a), expr_string(b))
        }
        VExprKind::Not(x) => format!("(not {})", expr_string(x)),
        VExprKind::Cast(n, x) => format!("({} {})", n, expr_string(x)),
        VExprKind::ReadFile(x) => format!("(read-file {})", expr_string(x)),
        VExprKind::WriteFile(a, b) => format!("(write-file {} {})", expr_string(a), expr_string(b)),
        VExprKind::AppendFile(a, b) => {
            format!("(append-file {} {})", expr_string(a), expr_string(b))
        }
        VExprKind::FileExists(x) => format!("(file-exists {})", expr_string(x)),
        VExprKind::Call(n, args) => format!(
            "(call {} {})",
            n,
            args.iter().map(expr_string).collect::<Vec<_>>().join(" ")
        ),
        VExprKind::Loop(l) => format!(
            "(loop_bounded (({} {}) {} {}) (({} {}) {}) (max_steps {}) {})",
            l.index,
            l.index_ty.label(),
            expr_string(&l.start),
            expr_string(&l.end),
            l.acc,
            l.acc_ty.label(),
            expr_string(&l.init),
            l.max_steps,
            expr_string(&l.step)
        ),
        VExprKind::BytesLen(x) => format!("(bytes-len {})", expr_string(x)),
        VExprKind::ByteAtOr(a, b, c) => format!(
            "(byte-at-or {} {} {})",
            expr_string(a),
            expr_string(b),
            expr_string(c)
        ),
        VExprKind::Array(args) => format!(
            "(array {})",
            args.iter().map(expr_string).collect::<Vec<_>>().join(" ")
        ),
        VExprKind::ArrayCap(n, args) => format!(
            "(array-cap {} {})",
            n,
            args.iter().map(expr_string).collect::<Vec<_>>().join(" ")
        ),
        VExprKind::Len(x) => format!("(len {})", expr_string(x)),
        VExprKind::GetOr(a, b, c) => format!(
            "(get-or {} {} {})",
            expr_string(a),
            expr_string(b),
            expr_string(c)
        ),
        VExprKind::SetOr(a, b, c) => format!(
            "(set-or {} {} {})",
            expr_string(a),
            expr_string(b),
            expr_string(c)
        ),
        VExprKind::Map(n, x) => format!("(map {} {})", n, expr_string(x)),
        VExprKind::Filter(n, x) => format!("(filter {} {})", n, expr_string(x)),
        VExprKind::Fold(n, a, b) => {
            format!("(fold {} {} {})", n, expr_string(a), expr_string(b))
        }
    }
}
