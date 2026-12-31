//! Loop purity, non-nesting and loop-bearing call checks for v1.0 (R14).

use std::collections::HashMap;

use crate::diagnostics::Diagnostic;
use crate::v10::ast::*;
use crate::v10::check::FuncSig;
fn contains_loop(e: &VExpr) -> bool {
    match &e.kind {
        VExprKind::Loop(_) => true,
        VExprKind::Let(bs, body) => {
            bs.iter().any(|b| contains_loop(&b.init)) || contains_loop(body)
        }
        VExprKind::If(c, t, el) => contains_loop(c) || contains_loop(t) || contains_loop(el),
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => contains_loop(x),
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            contains_loop(a) || contains_loop(b)
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            args.iter().any(contains_loop)
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            contains_loop(a) || contains_loop(b) || contains_loop(c)
        }
        VExprKind::Fold(_, init, a) => contains_loop(init) || contains_loop(a),
        VExprKind::Lit(_) | VExprKind::Ident(_) => false,
    }
}

fn cap_level(cap: &str) -> u8 {
    match cap {
        "fs_write" => 2,
        "fs_read" => 1,
        _ => 0,
    }
}

fn diag(diags: &mut Vec<Diagnostic>, code: &str, e: &VExpr, msg: String, hint: &str) {
    diags.push(Diagnostic::new(code, &e.node, e.line, e.col, msg, hint));
}

fn scan_step(
    e: &VExpr,
    caller_cap: &str,
    sigs: &HashMap<String, FuncSig>,
    has_loop: &HashMap<String, bool>,
    diags: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        VExprKind::Ret(_) => diag(
            diags,
            "E_LOOP_BODY",
            e,
            "(ret ...) is forbidden inside loop_bounded step".into(),
            "Use if/let and the accumulator value instead of early return in a loop.",
        ),
        VExprKind::ReadFile(x) | VExprKind::FileExists(x) => {
            if cap_level(caller_cap) >= 1 {
                diag(
                    diags,
                    "E_CAP_DENIED",
                    e,
                    "File I/O is forbidden inside loop_bounded step".into(),
                    "Loop steps must stay pure; perform I/O before or after the loop.",
                );
            }
            scan_step(x, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            if cap_level(caller_cap) >= 2 {
                diag(
                    diags,
                    "E_CAP_DENIED",
                    e,
                    "File I/O is forbidden inside loop_bounded step".into(),
                    "Loop steps must stay pure; perform I/O before or after the loop.",
                );
            }
            scan_step(a, caller_cap, sigs, has_loop, diags);
            scan_step(b, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Call(name, args) => {
            if let Some(sig) = sigs.get(name) {
                let callee_level = cap_level(&sig.cap);
                if cap_level(caller_cap) >= callee_level && callee_level > 0 {
                    diag(
                        diags,
                        "E_CAP_DENIED",
                        e,
                        format!(
                            "Call to '{}' with (cap {}) is forbidden inside loop_bounded step",
                            name, sig.cap
                        ),
                        "Loop steps may call only pure (cap none) functions.",
                    );
                }
                if has_loop.get(name).copied().unwrap_or(false) {
                    diag(
                        diags,
                        "E_LOOP_BOUND",
                        e,
                        format!(
                            "Loop step cannot call '{}' because it contains loop_bounded",
                            name
                        ),
                        "Call loop-free helpers from a loop.",
                    );
                }
            }
            for a in args {
                scan_step(a, caller_cap, sigs, has_loop, diags);
            }
        }
        VExprKind::Let(bs, body) => {
            for b in bs {
                scan_step(&b.init, caller_cap, sigs, has_loop, diags);
            }
            scan_step(body, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::If(c, t, el) => {
            scan_step(c, caller_cap, sigs, has_loop, diags);
            scan_step(t, caller_cap, sigs, has_loop, diags);
            scan_step(el, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Bin(_, a, b) => {
            scan_step(a, caller_cap, sigs, has_loop, diags);
            scan_step(b, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Not(x) | VExprKind::Cast(_, x) | VExprKind::BytesLen(x) | VExprKind::Len(x) => {
            scan_step(x, caller_cap, sigs, has_loop, diags)
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            scan_step(a, caller_cap, sigs, has_loop, diags);
            scan_step(b, caller_cap, sigs, has_loop, diags);
            scan_step(c, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Array(xs) | VExprKind::ArrayCap(_, xs) => {
            for x in xs {
                scan_step(x, caller_cap, sigs, has_loop, diags);
            }
        }
        VExprKind::Map(cb, x) | VExprKind::Filter(cb, x) => {
            if has_loop.get(cb).copied().unwrap_or(false) {
                diag(
                    diags,
                    "E_LOOP_BOUND",
                    e,
                    format!(
                        "Loop step cannot invoke callback '{}' because it contains loop_bounded",
                        cb
                    ),
                    "Use a loop-free callback inside a loop step.",
                );
            }
            scan_step(x, caller_cap, sigs, has_loop, diags)
        }
        VExprKind::Fold(cb, init, a) => {
            if has_loop.get(cb).copied().unwrap_or(false) {
                diag(
                    diags,
                    "E_LOOP_BOUND",
                    e,
                    format!(
                        "Loop step cannot invoke callback '{}' because it contains loop_bounded",
                        cb
                    ),
                    "Use a loop-free callback inside a loop step.",
                );
            }
            scan_step(init, caller_cap, sigs, has_loop, diags);
            scan_step(a, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Loop(_) | VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

fn walk_loops(
    e: &VExpr,
    inside_loop: bool,
    caller_cap: &str,
    sigs: &HashMap<String, FuncSig>,
    has_loop: &HashMap<String, bool>,
    diags: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        VExprKind::Loop(l) => {
            if inside_loop {
                diag(
                    diags,
                    "E_LOOP_BOUND",
                    e,
                    "Nested loop_bounded is forbidden".into(),
                    "Use sequential loops; nested loops multiply iteration budgets.",
                );
            }
            scan_step(&l.step, caller_cap, sigs, has_loop, diags);
            walk_loops(&l.start, true, caller_cap, sigs, has_loop, diags);
            walk_loops(&l.end, true, caller_cap, sigs, has_loop, diags);
            walk_loops(&l.init, true, caller_cap, sigs, has_loop, diags);
            walk_loops(&l.step, true, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Let(bs, body) => {
            for b in bs {
                walk_loops(&b.init, inside_loop, caller_cap, sigs, has_loop, diags);
            }
            walk_loops(body, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::If(c, t, el) => {
            walk_loops(c, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(t, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(el, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => walk_loops(x, inside_loop, caller_cap, sigs, has_loop, diags),
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            walk_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(b, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Call(_, args) | VExprKind::Array(args) | VExprKind::ArrayCap(_, args) => {
            for a in args {
                walk_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
            }
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            walk_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(b, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(c, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Fold(_, init, a) => {
            walk_loops(init, inside_loop, caller_cap, sigs, has_loop, diags);
            walk_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

pub fn check(
    module: &VModule,
    sigs: &HashMap<String, FuncSig>,
    edges: &HashMap<String, Vec<String>>,
    diags: &mut Vec<Diagnostic>,
) {
    let mut has_loop: HashMap<String, bool> = HashMap::new();
    for f in &module.functions {
        let in_examples = f
            .examples
            .iter()
            .any(|ex| ex.args.iter().any(|(_, v)| contains_loop(v)) || contains_loop(&ex.expected));
        has_loop.insert(f.name.clone(), contains_loop(&f.body) || in_examples);
    }
    loop {
        let mut changed = false;
        for f in &module.functions {
            if has_loop.get(&f.name).copied().unwrap_or(false) {
                continue;
            }
            let mut hit = false;
            if let Some(nexts) = edges.get(&f.name) {
                for n in nexts {
                    if has_loop.get(n).copied().unwrap_or(false) {
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                has_loop.insert(f.name.clone(), true);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for f in &module.functions {
        let cap = f.cap.clone().unwrap_or_else(|| "none".into());
        walk_loops(&f.body, false, &cap, sigs, &has_loop, diags);
        for ex in &f.examples {
            for (_, v) in &ex.args {
                walk_loops(v, false, &cap, sigs, &has_loop, diags);
            }
            walk_loops(&ex.expected, false, &cap, sigs, &has_loop, diags);
        }
    }
}
