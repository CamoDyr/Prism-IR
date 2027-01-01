//! Reserved identifier validation for v1.0 modules.

use crate::diagnostics::Diagnostic;
use crate::literals::is_reserved;
use crate::v10::ast::*;

fn runtime_reserved(name: &str) -> bool {
    matches!(name, "fuel" | "prism_charge" | "prism_panic")
        || name.starts_with("prism_")
        || name.starts_with("Prism")
        || name.starts_with("PRISM_")
        || name.starts_with("_prism_")
}

fn reserved(name: &str) -> bool {
    if matches!(name, "fn" | "type" | "struct" | "impl" | "match") || runtime_reserved(name) {
        return false;
    }
    is_reserved(name)
}

// Runtime helpers are mangled away by codegen, so only import aliases (which are
// emitted verbatim) must reject them here.
pub(super) fn is_reserved_alias(name: &str) -> bool {
    reserved(name) || runtime_reserved(name)
}

fn bad(diags: &mut Vec<Diagnostic>, name: &str, line: usize, col: usize, what: &str) {
    if reserved(name) {
        diags.push(Diagnostic::new(
            "E_RESERVED_IDENT",
            name,
            line,
            col,
            format!("Reserved identifier '{}' cannot be used for {}", name, what),
            "Choose a non-reserved name.",
        ));
    }
}

fn walk(e: &VExpr, diags: &mut Vec<Diagnostic>) {
    match &e.kind {
        VExprKind::Let(bs, body) => {
            for b in bs {
                bad(diags, &b.name, b.line, b.col, "a let binding");
                walk(&b.init, diags);
            }
            walk(body, diags);
        }
        VExprKind::If(c, t, el) => {
            walk(c, diags);
            walk(t, diags);
            walk(el, diags);
        }
        VExprKind::Loop(l) => {
            bad(diags, &l.index, l.start.line, l.start.col, "a loop index");
            bad(
                diags,
                &l.acc,
                l.start.line,
                l.start.col,
                "a loop accumulator",
            );
            walk(&l.start, diags);
            walk(&l.end, diags);
            walk(&l.init, diags);
            walk(&l.step, diags);
        }
        VExprKind::Ret(x)
        | VExprKind::Not(x)
        | VExprKind::Cast(_, x)
        | VExprKind::ReadFile(x)
        | VExprKind::FileExists(x)
        | VExprKind::BytesLen(x)
        | VExprKind::Len(x)
        | VExprKind::Map(_, x)
        | VExprKind::Filter(_, x) => walk(x, diags),
        VExprKind::Bin(_, a, b) | VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
            walk(a, diags);
            walk(b, diags);
        }
        VExprKind::ByteAtOr(a, b, c) | VExprKind::GetOr(a, b, c) | VExprKind::SetOr(a, b, c) => {
            walk(a, diags);
            walk(b, diags);
            walk(c, diags);
        }
        VExprKind::Call(_, xs) | VExprKind::Array(xs) | VExprKind::ArrayCap(_, xs) => {
            for x in xs {
                walk(x, diags);
            }
        }
        VExprKind::Fold(_, init, a) => {
            walk(init, diags);
            walk(a, diags);
        }
        VExprKind::Lit(_) | VExprKind::Ident(_) => {}
    }
}

pub fn check(module: &VModule, diags: &mut Vec<Diagnostic>) {
    for f in &module.functions {
        bad(diags, &f.name, f.line, f.col, "a function name");
        for p in &f.params {
            bad(diags, &p.name, p.line, p.col, "a parameter name");
        }
        for c in f.pres.iter().chain(f.posts.iter()) {
            walk(&c.expr, diags);
        }
        for ex in &f.examples {
            for (_, v) in &ex.args {
                walk(v, diags);
            }
            walk(&ex.expected, diags);
        }
        walk(&f.body, diags);
    }
    for u in &module.uses {
        for item in &u.items {
            bad(diags, &item.alias, item.line, item.col, "an import alias");
        }
    }
    if let Some(lib) = &module.lib {
        bad(diags, &lib.name, lib.line, lib.col, "a library name");
        for e in &lib.exports {
            bad(diags, e, lib.line, lib.col, "an export name");
        }
    }
}
