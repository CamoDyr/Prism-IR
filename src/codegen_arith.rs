//! Checked integer arithmetic emission for generated Rust.
//!
//! Integer `+ - * /` in Prism-IR must never wrap silently. The generated Rust uses
//! `checked_*` with a deterministic panic message on overflow or division by zero.
//! Floating-point arithmetic keeps IEEE-754 semantics.

use crate::ast::{BinOp, Expr, ExprKind, Type};
use crate::literals::{escape_rust_string, truncate_node};

fn emit_arg(e: &Expr, level: usize) -> String {
    if matches!(e.ty, Some(Type::U32 | Type::I64)) {
        if let ExprKind::Binary(op, ..) = &e.kind {
            if op.is_arith() {
                return crate::codegen_rust::emit_outer(e, level);
            }
        }
    }
    crate::codegen_rust::emit_operand(e, level)
}

pub(crate) fn emit_arith(op: BinOp, l: &Expr, r: &Expr, level: usize) -> Option<String> {
    let ty = l.ty.or(r.ty)?;
    if !matches!(ty, Type::U32 | Type::I64) {
        return None;
    }
    let (method, what) = match op {
        BinOp::Add => ("checked_add", "add"),
        BinOp::Sub => ("checked_sub", "sub"),
        BinOp::Mul => ("checked_mul", "mul"),
        BinOp::Div => ("checked_div", "div"),
        _ => return None,
    };
    let msg = format!(
        "Prism-IR {} failure (overflow or division by zero): ({} {} {})",
        what,
        op.symbol(),
        truncate_node(&l.canon),
        truncate_node(&r.canon)
    );
    Some(format!(
        "{}.{}({}).expect(\"{}\")",
        emit_arg(l, level),
        method,
        emit_arg(r, level),
        escape_rust_string(&msg)
    ))
}

#[cfg(test)]
mod tests {
    use crate::compile_source;

    #[test]
    fn integer_ops_are_checked_and_float_ops_stay_ieee() {
        let src = r#"
(fn ints ((x i64) (y i64)) -> i64
  (cap none) (pre true) (post true) (example (x 1) (y 2) => 7)
  (+ (+ x 3) (- 4 (/ y 2))))
(fn floats ((x f64)) -> f64
  (cap none) (pre true) (post true) (example (x 2.0) => 5.0)
  (+ (* x 2.0) (/ 2.0 2.0)))
"#;
        let c = compile_source(src).expect("source compiles");
        let ints = &c.rust[..c.rust.find("fn floats").unwrap()];
        assert!(ints.contains("checked_add"));
        assert!(ints.contains("checked_sub"));
        assert!(ints.contains("checked_div"));
        assert!(ints.contains("Prism-IR add failure"));
        let floats = &c.rust[c.rust.find("fn floats").unwrap()..];
        assert!(floats.contains(" * 2.0"));
        assert!(!floats.contains("checked_"));
    }

    #[test]
    fn multiplication_uses_checked_mul() {
        let src = "(fn f ((x i64)) -> i64 (cap none) (pre true) (post true) (example (x 2) => 6) (* x 3))";
        let c = compile_source(src).expect("source compiles");
        assert!(c.rust.contains("checked_mul"));
        assert!(c.rust.contains("Prism-IR mul failure"));
    }
}
