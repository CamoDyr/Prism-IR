//! Deterministic safe Rust generation for Prism-IR v0.1.

use crate::ast::*;
use crate::codegen_fs;
use crate::literals::{escape_rust_string, render_literal};

fn ind(level: usize) -> String {
    "    ".repeat(level)
}

pub fn generate(module: &Module) -> String {
    let mut out = String::from(
        "#![forbid(unsafe_code)]\n#![allow(unused_variables, non_snake_case, unused_comparisons, unreachable_code, dead_code)]\n",
    );
    let usage = codegen_fs::module_fs_usage(module);
    if usage.any() {
        out.push_str(&codegen_fs::generate_helpers(usage));
    }
    for f in &module.functions {
        out.push('\n');
        emit_fn(f, &mut out);
    }
    out.push_str("\n#[cfg(test)]\nmod tests {\n    use super::*;\n");
    for f in &module.functions {
        out.push('\n');
        emit_tests(f, &mut out);
    }
    out.push_str("}\n");
    out
}

fn params_sig(f: &Func) -> String {
    f.params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty.rust_type()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_branch(e: &Expr, level: usize) -> String {
    match &e.kind {
        ExprKind::Ret(inner) => format!("return {};", emit_outer(inner, level)),
        _ => emit_outer(e, level),
    }
}

/// Emit an expression in an outer position (block tail, condition, initializer, return).
/// Binary/unary/cast expressions drop their outermost parentheses here; operands keep them.
fn emit_outer(e: &Expr, level: usize) -> String {
    match &e.kind {
        ExprKind::Binary(op, l, r) => format!(
            "{} {} {}",
            emit_operand(l, level),
            op.symbol(),
            emit_operand(r, level)
        ),
        ExprKind::Not(inner) => format!("!{}", emit_operand(inner, level)),
        ExprKind::ToF64(inner) => format!("{} as f64", emit_operand(inner, level)),
        _ => emit_expr(e, level),
    }
}

/// Emit an operand, keeping precedence parentheses for nested operator and block forms.
fn emit_operand(e: &Expr, level: usize) -> String {
    match &e.kind {
        ExprKind::Lit(_)
        | ExprKind::Ident(_)
        | ExprKind::ReadFile(_)
        | ExprKind::WriteFile(..)
        | ExprKind::AppendFile(..)
        | ExprKind::FileExists(_)
        | ExprKind::Call(_) => emit_expr(e, level),
        ExprKind::Binary(..) | ExprKind::Not(_) | ExprKind::ToF64(_) => emit_expr(e, level),
        ExprKind::If(..) | ExprKind::Let(..) | ExprKind::Ret(_) | ExprKind::Loop(_) => {
            format!("({})", emit_expr(e, level))
        }
    }
}

fn emit_expr(e: &Expr, level: usize) -> String {
    match &e.kind {
        ExprKind::Lit(lit) => render_literal(lit, e.ty.unwrap_or(Type::I64)),
        ExprKind::Ident(name) => name.clone(),
        ExprKind::ReadFile(arg) => format!("crate::prism_read_file({})", emit_outer(arg, level)),
        ExprKind::FileExists(arg) => {
            format!("crate::prism_file_exists({})", emit_outer(arg, level))
        }
        ExprKind::WriteFile(path, content) => format!(
            "crate::prism_write_file({}, {})",
            emit_outer(path, level),
            emit_outer(content, level)
        ),
        ExprKind::AppendFile(path, content) => format!(
            "crate::prism_append_file({}, {})",
            emit_outer(path, level),
            emit_outer(content, level)
        ),
        ExprKind::Call(c) => format!(
            "{}({})",
            c.name,
            c.args
                .iter()
                .map(|a| emit_outer(a, level))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ExprKind::Loop(l) => emit_loop(l, level),
        ExprKind::Ret(inner) => format!("{{ return {}; }}", emit_outer(inner, level)),
        ExprKind::Not(_) | ExprKind::ToF64(_) | ExprKind::Binary(..) => {
            format!("({})", emit_outer(e, level))
        }
        ExprKind::If(c, t, el) => format!(
            "if {} {{\n{}{}\n{}}} else {{\n{}{}\n{}}}",
            emit_outer(c, level),
            ind(level + 1),
            emit_branch(t, level + 1),
            ind(level),
            ind(level + 1),
            emit_branch(el, level + 1),
            ind(level)
        ),
        ExprKind::Let(bs, body) => {
            let mut s = String::from("{\n");
            for b in bs {
                s.push_str(&format!(
                    "{}let {}: {} = {};\n",
                    ind(level + 1),
                    b.name,
                    b.ty.rust_type(),
                    emit_outer(&b.init, level + 1)
                ));
            }
            s.push_str(&format!(
                "{}{}\n{}}}",
                ind(level + 1),
                emit_outer(body, level + 1),
                ind(level)
            ));
            s
        }
    }
}

fn emit_loop(l: &LoopExpr, level: usize) -> String {
    let tag = format!("{}_{}", l.max_line.max(1), l.max_col.max(1));
    let start_tmp = format!("__prism_start_{}", tag);
    let end_tmp = format!("__prism_end_{}", tag);
    let span_tmp = format!("__prism_span_{}", tag);
    let idx_ty = l.index_ty.rust_type();
    let acc_ty = l.acc_ty.rust_type();
    let inner = ind(level + 1);
    let inner2 = ind(level + 2);
    let close = ind(level);
    let start = emit_outer(&l.start, level + 1);
    let end = emit_outer(&l.end, level + 1);
    let init = emit_outer(&l.init, level + 1);
    let step = emit_outer(&l.step, level + 2);
    format!(
        "{{\n{inner}let {start_tmp}: {idx_ty} = {start};\n{inner}let {end_tmp}: {idx_ty} = {end};\n{inner}let mut {acc}: {acc_ty} = {init};\n{inner}let {span_tmp}: i128 = ({end_tmp} as i128).checked_sub({start_tmp} as i128).unwrap_or(0);\n{inner}assert!({span_tmp} <= {max_steps}i128, \"Loop bound exceeded\");\n{inner}for {index} in {start_tmp}..{end_tmp} {{\n{inner2}{acc} = {step};\n{inner}}}\n{inner}{acc}\n{close}}}",
        acc = l.acc,
        index = l.index,
        max_steps = l.max_steps,
    )
}

pub(crate) fn emit_fn(f: &Func, out: &mut String) {
    out.push_str(&format!(
        "pub fn {}({}) -> {} {{\n",
        f.name,
        params_sig(f),
        f.ret.rust_type()
    ));
    for c in &f.pres {
        let cond = emit_outer(&c.expr, 1);
        let msg = format!("Precondition failed: {}", c.expr.canon);
        out.push_str(&format!(
            "    assert!({}, \"{}\");\n",
            cond,
            escape_rust_string(&msg)
        ));
    }
    let ret = f.ret.rust_type();
    let tail = emit_branch(&f.body, 2);
    if tail.contains('\n') {
        out.push_str(&format!(
            "    let result: {} = (|| -> {} {{\n{}{}\n    }})();\n",
            ret,
            ret,
            ind(2),
            tail
        ));
    } else {
        out.push_str(&format!(
            "    let result: {} = (|| -> {} {{ {} }})();\n",
            ret, ret, tail
        ));
    }
    for c in &f.posts {
        let cond = emit_outer(&c.expr, 1);
        let msg = format!("Postcondition failed: {}", c.expr.canon);
        out.push_str(&format!(
            "    assert!({}, \"{}\");\n",
            cond,
            escape_rust_string(&msg)
        ));
    }
    out.push_str("    result\n}\n");
}

pub(crate) fn emit_tests(f: &Func, out: &mut String) {
    out.push_str(&format!(
        "    #[test]\n    fn test_{}_examples() {{\n",
        f.name
    ));
    for (i, ex) in f.examples.iter().enumerate() {
        let args: Vec<String> = ex
            .args
            .iter()
            .zip(f.params.iter())
            .map(|((_, lit), param)| render_literal(lit, param.ty))
            .collect();
        let call = format!("{}({})", f.name, args.join(", "));
        let expected = render_literal(&ex.expected, f.ret);
        if f.ret == Type::F64 {
            out.push_str(&format!(
                "        assert!(({} - {}).abs() < 1e-9, \"example {}\");\n",
                call,
                expected,
                i + 1
            ));
        } else {
            out.push_str(&format!(
                "        assert_eq!({}, {}, \"example {}\");\n",
                call,
                expected,
                i + 1
            ));
        }
    }
    out.push_str("    }\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    #[test]
    fn emits_header_iife_contracts_and_tests() {
        let src = "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 1) (ret x))";
        let r = lex(src);
        let (mut m, d) = parse(&r.tokens);
        assert!(d.is_empty());
        assert!(crate::types::check(&mut m).is_empty());
        let rust = generate(&m);
        assert!(rust.starts_with("#![forbid(unsafe_code)]\n"));
        assert!(rust.contains("assert!(x > 0u32, \"Precondition failed: (> x 0)\")"));
        assert!(rust.contains("assert!(result >= 1u32, \"Postcondition failed: (>= result 1)\")"));
        assert!(rust.contains("(|| -> u32 { return x; })()"));
        assert!(rust.contains("assert_eq!(f(1u32), 1u32, \"example 1\")"));
        assert!(!rust.contains("unsafe {"));
    }
}
