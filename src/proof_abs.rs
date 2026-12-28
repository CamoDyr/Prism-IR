//! Abstract values and interval arithmetic for the conservative contract prover.

use crate::ast::*;

#[derive(Clone, Debug)]
pub(super) struct Abs {
    pub(super) ty: Type,
    pub(super) lo: Option<i128>,
    pub(super) hi: Option<i128>,
    pub(super) b: Option<bool>,
    pub(super) f: Option<f64>,
    pub(super) s: Option<String>,
}

impl Abs {
    pub(super) fn of_type(ty: Type) -> Self {
        let (lo, hi) = match ty {
            Type::U32 => (Some(0), Some(4_294_967_295)),
            Type::I64 => (
                Some(-9_223_372_036_854_775_808),
                Some(9_223_372_036_854_775_807),
            ),
            _ => (None, None),
        };
        Abs {
            ty,
            lo,
            hi,
            b: None,
            f: None,
            s: None,
        }
    }

    pub(super) fn int(v: i128, ty: Type) -> Self {
        Abs {
            ty,
            lo: Some(v),
            hi: Some(v),
            b: None,
            f: None,
            s: None,
        }
    }

    pub(super) fn boolean(v: Option<bool>) -> Self {
        Abs {
            ty: Type::Bool,
            lo: None,
            hi: None,
            b: v,
            f: None,
            s: None,
        }
    }

    pub(super) fn unknown(ty: Type) -> Self {
        Abs {
            ty,
            lo: None,
            hi: None,
            b: None,
            f: None,
            s: None,
        }
    }
}

pub(super) fn int_value(raw: &str, ty: Type) -> Option<i128> {
    if raw.contains('.') {
        return None;
    }
    let v = raw.parse::<i128>().ok()?;
    match ty {
        Type::U32 if (0..=4_294_967_295).contains(&v) => Some(v),
        Type::I64 if (-9_223_372_036_854_775_808..=9_223_372_036_854_775_807).contains(&v) => {
            Some(v)
        }
        _ => None,
    }
}

pub(super) fn arith(op: BinOp, l: &Abs, r: &Abs) -> Abs {
    let ty = if l.ty == Type::F64 || r.ty == Type::F64 {
        Type::F64
    } else {
        l.ty
    };
    if ty == Type::F64 {
        if let (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div, Some(a), Some(b)) =
            (op, l.f, r.f)
        {
            let v = match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div if b != 0.0 => a / b,
                _ => f64::NAN,
            };
            if v.is_finite() {
                let mut out = Abs::unknown(Type::F64);
                out.f = Some(v);
                out.lo = Some(0);
                out.hi = Some(0);
                return out;
            }
        }
        return Abs::unknown(Type::F64);
    }
    let (Some(al), Some(ah), Some(bl), Some(bh)) = (l.lo, l.hi, r.lo, r.hi) else {
        return Abs::unknown(ty);
    };
    let range = match op {
        BinOp::Add => al.checked_add(bl).zip(ah.checked_add(bh)),
        BinOp::Sub => al.checked_sub(bh).zip(ah.checked_sub(bl)),
        BinOp::Mul => {
            let vals = [
                al.checked_mul(bl),
                al.checked_mul(bh),
                ah.checked_mul(bl),
                ah.checked_mul(bh),
            ];
            if vals.iter().all(Option::is_some) {
                let nums = [
                    vals[0].unwrap(),
                    vals[1].unwrap(),
                    vals[2].unwrap(),
                    vals[3].unwrap(),
                ];
                Some((*nums.iter().min().unwrap(), *nums.iter().max().unwrap()))
            } else {
                None
            }
        }
        BinOp::Div => {
            if al == ah && bl == bh && bl != 0 {
                al.checked_div(bl).map(|v| (v, v))
            } else {
                None
            }
        }
        _ => None,
    };
    match range {
        Some((lo, hi)) => Abs {
            ty,
            lo: Some(lo),
            hi: Some(hi),
            b: None,
            f: None,
            s: None,
        },
        None => Abs::unknown(ty),
    }
}

pub(super) fn compare(op: BinOp, l: &Abs, r: &Abs) -> Option<bool> {
    if op.is_logic() {
        return match op {
            BinOp::And => match (l.b, r.b) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            },
            BinOp::Or => match (l.b, r.b) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
            _ => None,
        };
    }
    if let (Some(a), Some(b)) = (l.f, r.f) {
        return match op {
            BinOp::Lt => Some(a < b),
            BinOp::Le => Some(a <= b),
            BinOp::Gt => Some(a > b),
            BinOp::Ge => Some(a >= b),
            BinOp::Eq => Some(a == b),
            BinOp::Ne => Some(a != b),
            _ => None,
        };
    }
    if let (Some(a), Some(b)) = (&l.s, &r.s) {
        return match op {
            BinOp::Eq => Some(a == b),
            BinOp::Ne => Some(a != b),
            _ => None,
        };
    }
    if let (Some(a), Some(b)) = (l.b, r.b) {
        if l.ty == Type::Bool {
            return match op {
                BinOp::Eq => Some(a == b),
                BinOp::Ne => Some(a != b),
                _ => None,
            };
        }
    }
    let (Some(al), Some(ah), Some(bl), Some(bh)) = (l.lo, l.hi, r.lo, r.hi) else {
        return None;
    };
    match op {
        BinOp::Lt => (ah < bl).then_some(true).or((al >= bh).then_some(false)),
        BinOp::Le => (ah <= bl).then_some(true).or((al > bh).then_some(false)),
        BinOp::Gt => (al > bh).then_some(true).or((ah <= bl).then_some(false)),
        BinOp::Ge => (al >= bh).then_some(true).or((ah < bl).then_some(false)),
        BinOp::Eq => {
            if al == ah && bl == bh && al == bl {
                Some(true)
            } else if ah < bl || bh < al {
                Some(false)
            } else {
                None
            }
        }
        BinOp::Ne => compare(BinOp::Eq, l, r).map(|v| !v),
        _ => None,
    }
}
