//! Rust expression emission for v1.0 codegen.

use crate::ast::BinOp;
use crate::v10::ast::*;
use crate::v10::cg::rust::RustGen;
use crate::v10::cg::util::{int_ty_name, rust_lit, rust_ty};
use std::collections::HashMap;
impl RustGen {
    pub(crate) fn expr(&mut self, e: &VExpr, env: &HashMap<String, String>) -> String {
        match &e.kind {
            VExprKind::Lit(lit) => {
                let ty = e.ty.clone().unwrap_or(Ty::U32);
                rust_lit(lit, &ty, self.profile)
            }
            VExprKind::Ident(name) => {
                let base = env
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("v_{}", crate::v10::cg::ident::ident_part(name)));
                if !self.profile.is_sw_gb() && matches!(e.ty, Some(Ty::Bytes { .. })) {
                    format!("{}.clone()", base)
                } else {
                    base
                }
            }
            VExprKind::Let(binds, body) => {
                let mut inner = env.clone();
                let mut lets = String::new();
                for b in binds {
                    let var = self.fresh(&b.name);
                    let init = self.expr(&b.init, &inner);
                    lets.push_str(&format!(
                        "let {}: {} = {}; ",
                        var,
                        rust_ty(&b.ty, self.profile),
                        init
                    ));
                    inner.insert(b.name.clone(), var);
                }
                let body_code = self.expr(body, &inner);
                format!("{{ {} {} }}", lets, body_code)
            }
            VExprKind::If(c, t, el) => {
                let cond = self.expr(c, env);
                let then = self.expr(t, env);
                let et = self.expr(el, env);
                format!("if ({}) {{ {} }} else {{ {} }}", cond, then, et)
            }
            VExprKind::Ret(inner) => format!("return Ok({})", self.expr(inner, env)),
            VExprKind::Not(inner) => format!("(!({}))", self.expr(inner, env)),
            VExprKind::Bin(op, l, r) => self.emit_bin(*op, l, r, e, env),
            VExprKind::Cast(target, inner) => self.emit_cast(target, inner, env),
            VExprKind::ReadFile(arg) => {
                let p = self.expr(arg, env);
                format!(
                    "{{ let __p = {}; prism_charge(fuel, 1)?; prism_read_file(__p) }}",
                    p
                )
            }
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
                let p = self.expr(a, env);
                let c = self.expr(b, env);
                let append = matches!(e.kind, VExprKind::AppendFile(_, _));
                format!(
                    "{{ let __p = {}; let __c = {}; prism_charge(fuel, 1)?; prism_write_file(__p, __c, {}) }}",
                    p, c, append
                )
            }
            VExprKind::FileExists(arg) => {
                let p = self.expr(arg, env);
                format!(
                    "{{ let __p = {}; prism_charge(fuel, 1)?; prism_file_exists(__p) }}",
                    p
                )
            }
            VExprKind::Call(name, args) => {
                let ab: Vec<String> = args.iter().map(|a| self.expr(a, env)).collect();
                let target = self.with_fuel_name(name);
                if ab.is_empty() {
                    format!("{}(fuel, depth + 1)?", target)
                } else {
                    format!("{}({}, fuel, depth + 1)?", target, ab.join(", "))
                }
            }
            VExprKind::Loop(l) => self.emit_loop(l, env),
            VExprKind::BytesLen(x) => {
                let b = self.expr(x, env);
                if self.profile.is_sw_gb() {
                    format!("{{ let __b = {}; prism_charge(fuel, 1)?; __b.len }}", b)
                } else {
                    format!(
                        "{{ let __b = &({}); prism_charge(fuel, 1)?; prism_bytes_len(__b) }}",
                        b
                    )
                }
            }
            VExprKind::ByteAtOr(b, i, d) => {
                let bc = self.expr(b, env);
                let ic = self.expr(i, env);
                let dc = self.expr(d, env);
                if self.profile.is_sw_gb() {
                    format!(
                        "{{ let __b = {}; let __i = {}; let __d = {}; prism_charge(fuel, 1)?; __b.get_or(__i, __d) }}",
                        bc, ic, dc
                    )
                } else {
                    format!(
                        "{{ let __b = &({}); let __i = {}; let __d = {}; prism_charge(fuel, 1)?; prism_bytes_get_or(__b, __i, __d) }}",
                        bc, ic, dc
                    )
                }
            }
            VExprKind::Array(elems) => {
                let (et, n) = match &e.ty {
                    Some(Ty::Arr(t, n)) => (rust_ty(t, self.profile), *n),
                    _ => ("u32".to_string(), elems.len()),
                };
                let items: Vec<String> = elems.iter().map(|x| self.expr(x, env)).collect();
                format!("PrismArr::<{}, {}>::new(&[{}])", et, n, items.join(", "))
            }
            VExprKind::ArrayCap(n, elems) => {
                let et = match &e.ty {
                    Some(Ty::Arr(t, _)) => rust_ty(t, self.profile),
                    _ => "u32".to_string(),
                };
                let items: Vec<String> = elems.iter().map(|x| self.expr(x, env)).collect();
                format!("PrismArr::<{}, {}>::new(&[{}])", et, n, items.join(", "))
            }
            VExprKind::Len(a) => {
                let ac = self.expr(a, env);
                format!("{{ let __a = {}; prism_charge(fuel, 1)?; __a.len }}", ac)
            }
            VExprKind::GetOr(a, i, d) => {
                let ac = self.expr(a, env);
                let ic = self.expr(i, env);
                let dc = self.expr(d, env);
                format!(
                    "{{ let __a = {}; let __i = {}; let __d = {}; prism_charge(fuel, 1)?; __a.get_or(__i, __d) }}",
                    ac, ic, dc
                )
            }
            VExprKind::SetOr(a, i, v) => {
                let ac = self.expr(a, env);
                let ic = self.expr(i, env);
                let vc = self.expr(v, env);
                format!(
                    "{{ let __a = {}; let __i = {}; let __v = {}; prism_charge(fuel, 1)?; __a.set_or(__i, __v) }}",
                    ac, ic, vc
                )
            }
            VExprKind::Map(cb, a) => {
                let ac = self.expr(a, env);
                let out_ty = match &e.ty {
                    Some(Ty::Arr(t, _)) => rust_ty(t, self.profile),
                    _ => "u32".to_string(),
                };
                let target = self.with_fuel_name(cb);
                format!(
                    "prism_map({}, |__x, __f: &mut u64| -> Result<{}, PrismError> {{ {}(__x, __f, depth + 1) }}, fuel)?",
                    ac, out_ty, target
                )
            }
            VExprKind::Filter(cb, a) => {
                let ac = self.expr(a, env);
                let target = self.with_fuel_name(cb);
                format!(
                    "prism_filter({}, |__x, __f: &mut u64| -> Result<bool, PrismError> {{ {}(__x, __f, depth + 1) }}, fuel)?",
                    ac, target
                )
            }
            VExprKind::Fold(cb, init, a) => {
                let ic = self.expr(init, env);
                let ac = self.expr(a, env);
                let acc_ty = match &e.ty {
                    Some(t) => rust_ty(t, self.profile),
                    None => "u32".to_string(),
                };
                let target = self.with_fuel_name(cb);
                format!(
                    "prism_fold({}, {}, |__acc, __x, __f: &mut u64| -> Result<{}, PrismError> {{ {}(__acc, __x, __f, depth + 1) }}, fuel)?",
                    ic, ac, acc_ty, target
                )
            }
        }
    }
    fn emit_bin(
        &mut self,
        op: BinOp,
        l: &VExpr,
        r: &VExpr,
        e: &VExpr,
        env: &HashMap<String, String>,
    ) -> String {
        let lc = self.expr(l, env);
        let rc = self.expr(r, env);
        match op {
            BinOp::And => format!("(({}) && ({}))", lc, rc),
            BinOp::Or => format!("(({}) || ({}))", lc, rc),
            BinOp::Eq => format!("(({}) == ({}))", lc, rc),
            BinOp::Ne => format!("(({}) != ({}))", lc, rc),
            BinOp::Lt => format!("(({}) < ({}))", lc, rc),
            BinOp::Le => format!("(({}) <= ({}))", lc, rc),
            BinOp::Gt => format!("(({}) > ({}))", lc, rc),
            BinOp::Ge => format!("(({}) >= ({}))", lc, rc),
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                let ty = e.ty.clone().or_else(|| l.ty.clone()).unwrap_or(Ty::U32);
                if ty == Ty::F64 {
                    let op_s = match op {
                        BinOp::Add => "+",
                        BinOp::Sub => "-",
                        BinOp::Mul => "*",
                        _ => "/",
                    };
                    return format!("{{ let __l = {}; let __r = {}; __l {} __r }}", lc, rc, op_s);
                }
                let key = int_ty_name(&ty);
                if op == BinOp::Div {
                    return format!(
                        "{{ let __l = {}; let __r = {}; prism_div_{}(__l, __r)? }}",
                        lc, rc, key
                    );
                }
                let method = match op {
                    BinOp::Add => "checked_add",
                    BinOp::Sub => "checked_sub",
                    _ => "checked_mul",
                };
                format!(
                    "{{ let __l = {}; let __r = {}; __l.{}(__r).ok_or(PrismError::Overflow)? }}",
                    lc, rc, method
                )
            }
        }
    }
    fn emit_cast(&mut self, target: &str, inner: &VExpr, env: &HashMap<String, String>) -> String {
        let x = self.expr(inner, env);
        let src = inner.ty.clone().unwrap_or(Ty::U32);
        let tgt = match target {
            "to-u8" => Ty::U8,
            "to-u16" => Ty::U16,
            "to-u32" => Ty::U32,
            "to-u64" => Ty::U64,
            "to-i32" => Ty::I32,
            "to-i64" => Ty::I64,
            "to-f64" => Ty::F64,
            _ => Ty::U32,
        };
        if tgt == Ty::F64 {
            return match src {
                Ty::U8 | Ty::U16 | Ty::U32 | Ty::I32 => format!("f64::from({})", x),
                Ty::U64 => format!("prism_u64_to_f64({})", x),
                Ty::I64 => format!("prism_i64_to_f64({})", x),
                _ => x,
            };
        }
        if src == tgt {
            return x;
        }
        let tname = int_ty_name(&tgt);
        if src == Ty::F64 {
            return match tgt {
                Ty::U64 => format!("prism_f64_to_u64({})?", x),
                Ty::I64 => format!("prism_f64_to_i64({})?", x),
                Ty::U8 | Ty::U16 | Ty::U32 => format!(
                    "{}::try_from(prism_f64_to_u64({})?).map_err(|_| PrismError::Overflow)?",
                    tname, x
                ),
                Ty::I32 => format!(
                    "i32::try_from(prism_f64_to_i64({})?).map_err(|_| PrismError::Overflow)?",
                    x
                ),
                _ => x,
            };
        }
        format!(
            "{}::try_from({}).map_err(|_| PrismError::Overflow)?",
            tname, x
        )
    }

    fn emit_loop(&mut self, l: &VLoop, env: &HashMap<String, String>) -> String {
        let start = self.expr(&l.start, env);
        let end = self.expr(&l.end, env);
        let init = self.expr(&l.init, env);
        let idx = self.fresh("idx");
        let acc = self.fresh("acc");
        let next = self.fresh("next");
        let mut inner = env.clone();
        inner.insert(l.index.clone(), idx.clone());
        inner.insert(l.acc.clone(), acc.clone());
        let step = self.expr(&l.step, &inner);
        let it = rust_ty(&l.index_ty, self.profile);
        let at = rust_ty(&l.acc_ty, self.profile);
        format!(
            "{{ let mut {}: {} = {}; let __end: {} = {}; let mut {}: {} = {}; prism_charge(fuel, 1)?; while {} < __end {{ prism_charge(fuel, 1)?; let {}: {} = {}; {} = {}; {} = match {}.checked_add(1) {{ Some(v) => v, None => return Err(PrismError::Overflow) }}; }} {} }}",
            idx, it, start, it, end, acc, at, init, idx, next, at, step, acc, next, idx, idx, acc
        )
    }
}
