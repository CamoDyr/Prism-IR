//! Abstract expression evaluation and precondition interval refinement.

use std::collections::HashMap;

use super::proof_abs::{arith, compare, int_value, Abs};
use crate::ast::*;

pub(super) fn eval(e: &Expr, env: &HashMap<String, Abs>) -> Abs {
    let fallback_ty = e.ty.unwrap_or(Type::I64);
    match &e.kind {
        ExprKind::Lit(lit) => match &lit.kind {
            LitKind::Number(raw) if raw.contains('.') => match raw.parse::<f64>() {
                Ok(v) if v.is_finite() => {
                    let mut a = Abs::unknown(Type::F64);
                    a.f = Some(v);
                    a
                }
                _ => Abs::unknown(Type::F64),
            },
            LitKind::Number(raw) => match int_value(raw, fallback_ty) {
                Some(v) => Abs::int(v, fallback_ty),
                None => Abs::unknown(fallback_ty),
            },
            LitKind::Bool(b) => Abs::boolean(Some(*b)),
            LitKind::Str(s) => {
                let mut a = Abs::unknown(Type::Str);
                a.s = Some(s.clone());
                a
            }
        },
        ExprKind::Ident(name) => env
            .get(name)
            .cloned()
            .unwrap_or_else(|| Abs::unknown(fallback_ty)),
        ExprKind::Binary(op, l, r) => {
            let lv = eval(l, env);
            let rv = eval(r, env);
            if op.is_arith() {
                arith(*op, &lv, &rv)
            } else {
                Abs::boolean(compare(*op, &lv, &rv))
            }
        }
        ExprKind::Not(inner) => {
            let v = eval(inner, env);
            Abs::boolean(v.b.map(|b| !b))
        }
        ExprKind::ToF64(inner) => {
            let v = eval(inner, env);
            let mut a = Abs::unknown(Type::F64);
            if let (Some(lo), Some(hi)) = (v.lo, v.hi) {
                if lo == hi {
                    a.f = Some(lo as f64);
                }
            }
            a
        }
        ExprKind::Let(bs, body) => {
            let mut local = env.clone();
            for b in bs {
                let value = eval(&b.init, &local);
                local.insert(b.name.clone(), value);
            }
            eval(body, &local)
        }
        ExprKind::If(c, t, e2) => {
            let cv = eval(c, env);
            match cv.b {
                Some(true) => eval(t, env),
                Some(false) => eval(e2, env),
                None => {
                    let tv = eval(t, env);
                    let ev = eval(e2, env);
                    if tv.ty == ev.ty {
                        if let (Some(a), Some(b), Some(c), Some(d)) = (tv.lo, tv.hi, ev.lo, ev.hi) {
                            Abs {
                                ty: tv.ty,
                                lo: Some(a.min(c)),
                                hi: Some(b.max(d)),
                                b: tv.b.zip(ev.b).map(|(x, y)| x && y),
                                f: tv.f.zip(ev.f).filter(|(x, y)| x == y).map(|(x, _)| x),
                                s: tv.s.filter(|x| ev.s.as_ref() == Some(x)),
                            }
                        } else {
                            Abs::unknown(tv.ty)
                        }
                    } else {
                        Abs::unknown(tv.ty)
                    }
                }
            }
        }
        ExprKind::Ret(inner) => eval(inner, env),
        _ => Abs::unknown(fallback_ty),
    }
}

fn int_value_from_lit(lit: &Literal, ty: Type) -> Option<i128> {
    match &lit.kind {
        LitKind::Number(raw) => int_value(raw, ty),
        _ => None,
    }
}

pub(super) fn refine_atom(e: &Expr, env: &mut HashMap<String, Abs>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And, l, r) => {
            refine_atom(l, env);
            refine_atom(r, env);
        }
        ExprKind::Binary(op, l, r) if op.is_ord() || op.is_eq() => {
            let (name, lit, flipped) = match (&l.kind, &r.kind) {
                (ExprKind::Ident(n), ExprKind::Lit(lit)) => (n, lit, *op),
                (ExprKind::Lit(lit), ExprKind::Ident(n)) => {
                    let op2 = match op {
                        BinOp::Lt => BinOp::Gt,
                        BinOp::Le => BinOp::Ge,
                        BinOp::Gt => BinOp::Lt,
                        BinOp::Ge => BinOp::Le,
                        other => *other,
                    };
                    (n, lit, op2)
                }
                _ => return,
            };
            let Some(Abs {
                ty,
                lo: Some(lo),
                hi: Some(hi),
                ..
            }) = env.get_mut(name)
            else {
                return;
            };
            let Some(val) = int_value_from_lit(lit, *ty) else {
                return;
            };
            let new_range = match flipped {
                BinOp::Gt => val.checked_add(1).map(|v| ((*lo).max(v), *hi)),
                BinOp::Ge => Some(((*lo).max(val), *hi)),
                BinOp::Lt => val.checked_sub(1).map(|v| (*lo, (*hi).min(v))),
                BinOp::Le => Some((*lo, (*hi).min(val))),
                BinOp::Eq => Some(((*lo).max(val), (*hi).min(val))),
                _ => None,
            };
            if let Some((nlo, nhi)) = new_range {
                if nlo <= nhi {
                    *lo = nlo;
                    *hi = nhi;
                }
            }
        }
        _ => {}
    }
}
