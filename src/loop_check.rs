//! Loop purity and nesting checks for v0.3 loop_bounded.

use std::collections::HashMap;

use crate::ast::*;
use crate::calls::FnSig;
use crate::diagnostics::Diagnostic;

pub fn contains_loop(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Loop(_) => true,
        ExprKind::Call(c) => c.args.iter().any(contains_loop),
        ExprKind::Let(bs, body) => bs.iter().any(|b| contains_loop(&b.init)) || contains_loop(body),
        ExprKind::If(c, t, el) => contains_loop(c) || contains_loop(t) || contains_loop(el),
        ExprKind::Binary(_, l, r) => contains_loop(l) || contains_loop(r),
        ExprKind::Not(x)
        | ExprKind::ToF64(x)
        | ExprKind::Ret(x)
        | ExprKind::ReadFile(x)
        | ExprKind::FileExists(x) => contains_loop(x),
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => {
            contains_loop(a) || contains_loop(b)
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => false,
    }
}

fn cap_level(cap: &str) -> u8 {
    match cap {
        "fs_write" => 2,
        "fs_read" => 1,
        _ => 0,
    }
}

fn io_allowed(cap: &str, form: &str) -> bool {
    cap_level(cap) >= if form == "fs_write" { 2 } else { 1 }
}

pub fn check_loops(
    e: &Expr,
    inside_loop: bool,
    caller_cap: &str,
    sigs: &HashMap<String, FnSig>,
    has_loop: &HashMap<String, bool>,
    diags: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        ExprKind::Loop(l) => {
            if inside_loop {
                diags.push(Diagnostic::new(
                    "E_LOOP_BOUND",
                    &e.node(),
                    e.line,
                    e.col,
                    "Nested loop_bounded is forbidden in v0.3",
                    "Use sequential loops; nested or called loops could multiply iteration budgets.",
                ));
            }
            scan_loop_step(&l.step, caller_cap, sigs, has_loop, diags);
            check_loops(&l.start, true, caller_cap, sigs, has_loop, diags);
            check_loops(&l.end, true, caller_cap, sigs, has_loop, diags);
            check_loops(&l.init, true, caller_cap, sigs, has_loop, diags);
            check_loops(&l.step, true, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                check_loops(&b.init, inside_loop, caller_cap, sigs, has_loop, diags);
            }
            check_loops(body, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::If(c, t, el) => {
            check_loops(c, inside_loop, caller_cap, sigs, has_loop, diags);
            check_loops(t, inside_loop, caller_cap, sigs, has_loop, diags);
            check_loops(el, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Binary(_, l, r) => {
            check_loops(l, inside_loop, caller_cap, sigs, has_loop, diags);
            check_loops(r, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Call(c) => {
            for a in &c.args {
                check_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
            }
        }
        ExprKind::Not(x)
        | ExprKind::ToF64(x)
        | ExprKind::Ret(x)
        | ExprKind::ReadFile(x)
        | ExprKind::FileExists(x) => {
            check_loops(x, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => {
            check_loops(a, inside_loop, caller_cap, sigs, has_loop, diags);
            check_loops(b, inside_loop, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}

fn scan_loop_step(
    e: &Expr,
    caller_cap: &str,
    sigs: &HashMap<String, FnSig>,
    has_loop: &HashMap<String, bool>,
    diags: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        ExprKind::Ret(_) => diags.push(Diagnostic::new(
            "E_LOOP_BODY",
            &e.node(),
            e.line,
            e.col,
            "(ret ...) is forbidden inside loop_bounded step",
            "Use if/let and the accumulator value instead of early return in a loop.",
        )),
        ExprKind::ReadFile(x) | ExprKind::FileExists(x) => {
            if io_allowed(caller_cap, "fs_read") {
                diags.push(Diagnostic::new(
                    "E_CAP_DENIED",
                    &e.node(),
                    e.line,
                    e.col,
                    "File I/O is forbidden inside loop_bounded step",
                    "Loop steps must stay pure; perform I/O before or after the loop.",
                ));
            }
            scan_loop_step(x, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::WriteFile(a, b) | ExprKind::AppendFile(a, b) => {
            if io_allowed(caller_cap, "fs_write") {
                diags.push(Diagnostic::new(
                    "E_CAP_DENIED",
                    &e.node(),
                    e.line,
                    e.col,
                    "File I/O is forbidden inside loop_bounded step",
                    "Loop steps must stay pure; perform I/O before or after the loop.",
                ));
            }
            scan_loop_step(a, caller_cap, sigs, has_loop, diags);
            scan_loop_step(b, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Call(c) => {
            if let Some(sig) = sigs.get(&c.name) {
                let callee_level = cap_level(&sig.cap);
                if cap_level(caller_cap) >= callee_level && callee_level > 0 {
                    diags.push(Diagnostic::new(
                        "E_CAP_DENIED",
                        &e.node(),
                        e.line,
                        e.col,
                        format!(
                            "Call to '{}' with (cap {}) is forbidden inside loop_bounded step",
                            c.name, sig.cap
                        ),
                        "Loop steps may call only pure (cap none) functions.",
                    ));
                }
                if has_loop.get(&c.name).copied().unwrap_or(false) {
                    diags.push(Diagnostic::new(
                        "E_LOOP_BOUND",
                        &e.node(),
                        e.line,
                        e.col,
                        format!("Loop step cannot call '{}' because it contains loop_bounded", c.name),
                        "Call loop-free helpers from a loop; sequential loops are allowed at top level.",
                    ));
                }
            }
            for a in &c.args {
                scan_loop_step(a, caller_cap, sigs, has_loop, diags);
            }
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                scan_loop_step(&b.init, caller_cap, sigs, has_loop, diags);
            }
            scan_loop_step(body, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::If(c, t, el) => {
            scan_loop_step(c, caller_cap, sigs, has_loop, diags);
            scan_loop_step(t, caller_cap, sigs, has_loop, diags);
            scan_loop_step(el, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Binary(_, l, r) => {
            scan_loop_step(l, caller_cap, sigs, has_loop, diags);
            scan_loop_step(r, caller_cap, sigs, has_loop, diags);
        }
        ExprKind::Not(x) | ExprKind::ToF64(x) => {
            scan_loop_step(x, caller_cap, sigs, has_loop, diags)
        }
        ExprKind::Loop(_) | ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}
