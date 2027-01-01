//! Python expression emission for v10 codegen.

use std::collections::HashMap;

use crate::ast::BinOp;
use crate::v10::ast::*;
use crate::v10::cg::py::PyGen;
use crate::v10::cg::util::{py_default, py_lit, ty_key};

impl PyGen {
    pub(crate) fn expr(&mut self, e: &VExpr, env: &HashMap<String, String>) -> String {
        match &e.kind {
            VExprKind::Lit(lit) => {
                let ty = e.ty.clone().unwrap_or(Ty::U32);
                py_lit(lit, &ty)
            }
            VExprKind::Ident(name) => env
                .get(name)
                .cloned()
                .unwrap_or_else(|| format!("v_{}", crate::v10::cg::ident::ident_part(name))),
            VExprKind::Let(binds, body) => {
                let mut cur = env.clone();
                let mut lambdas = Vec::new();
                for b in binds {
                    let var = self.fresh(&b.name);
                    let init = self.expr(&b.init, &cur);
                    cur.insert(b.name.clone(), var.clone());
                    lambdas.push((var, init));
                }
                let mut code = self.expr(body, &cur);
                for (var, init) in lambdas.into_iter().rev() {
                    code = format!("(lambda {}: {})({})", var, code, init);
                }
                code
            }
            VExprKind::If(c, t, el) => {
                let cond = self.expr(c, env);
                let th = self.expr(t, env);
                let e2 = self.expr(el, env);
                format!("(({}) if ({}) else ({}))", th, cond, e2)
            }
            VExprKind::Ret(inner) => format!(
                "(_ for _ in ()).throw(_PrismReturn({}))",
                self.expr(inner, env)
            ),
            VExprKind::Not(inner) => format!("(not ({}))", self.expr(inner, env)),
            VExprKind::Bin(op, l, r) => self.emit_bin(*op, l, r, e, env),
            VExprKind::Cast(target, inner) => self.emit_cast(target, inner, env),
            VExprKind::ReadFile(x) => format!("_prism_read_file({})", self.expr(x, env)),
            VExprKind::WriteFile(a, b) | VExprKind::AppendFile(a, b) => {
                let append = matches!(e.kind, VExprKind::AppendFile(_, _));
                format!(
                    "_prism_write_file({}, {}, {})",
                    self.expr(a, env),
                    self.expr(b, env),
                    if append { "True" } else { "False" }
                )
            }
            VExprKind::FileExists(x) => format!("_prism_file_exists({})", self.expr(x, env)),
            VExprKind::Call(name, args) => {
                let ab: Vec<String> = args.iter().map(|a| self.expr(a, env)).collect();
                let target = self.py_name(name);
                if ab.is_empty() {
                    format!("{}(fuel)", target)
                } else {
                    format!("{}({}, fuel)", target, ab.join(", "))
                }
            }
            VExprKind::Loop(l) => self.emit_loop(l, env),
            VExprKind::BytesLen(x) => format!("_prism_bytes_len({}, fuel)", self.expr(x, env)),
            VExprKind::ByteAtOr(b, i, d) => format!(
                "_prism_byte_at_or({}, {}, {}, fuel)",
                self.expr(b, env),
                self.expr(i, env),
                self.expr(d, env)
            ),
            VExprKind::Array(elems) => self.emit_array(elems, None, e, env),
            VExprKind::ArrayCap(n, elems) => self.emit_array(elems, Some(*n), e, env),
            VExprKind::Len(a) => format!("_prism_len({}, fuel)", self.expr(a, env)),
            VExprKind::GetOr(a, i, d) => format!(
                "_prism_get_or({}, {}, {}, fuel)",
                self.expr(a, env),
                self.expr(i, env),
                self.expr(d, env)
            ),
            VExprKind::SetOr(a, i, v) => format!(
                "_prism_set_or({}, {}, {}, fuel)",
                self.expr(a, env),
                self.expr(i, env),
                self.expr(v, env)
            ),
            VExprKind::Map(cb, a) => {
                let default = self.default_of_array_expr(e);
                format!(
                    "_prism_map({}, {}, fuel, {})",
                    self.expr(a, env),
                    self.cb_ref(cb),
                    default
                )
            }
            VExprKind::Filter(cb, a) => format!(
                "_prism_filter({}, {}, fuel)",
                self.expr(a, env),
                self.cb_ref(cb)
            ),
            VExprKind::Fold(cb, init, a) => format!(
                "_prism_fold({}, {}, {}, fuel)",
                self.cb_ref(cb),
                self.expr(init, env),
                self.expr(a, env)
            ),
        }
    }

    fn cb_ref(&self, name: &str) -> String {
        self.py_name(name)
    }

    fn default_of_array_expr(&self, e: &VExpr) -> String {
        match &e.ty {
            Some(Ty::Arr(t, _)) => py_default(t),
            _ => "0".into(),
        }
    }

    fn emit_array(
        &mut self,
        elems: &[VExpr],
        cap: Option<usize>,
        e: &VExpr,
        env: &HashMap<String, String>,
    ) -> String {
        let (elem_ty, n) = match &e.ty {
            Some(Ty::Arr(t, n)) => ((**t).clone(), cap.unwrap_or(*n)),
            _ => (Ty::U32, cap.unwrap_or(elems.len())),
        };
        let items: Vec<String> = elems.iter().map(|x| self.expr(x, env)).collect();
        format!(
            "_prism_array([{}], {}, {})",
            items.join(", "),
            n,
            py_default(&elem_ty)
        )
    }

    fn emit_loop(&mut self, l: &VLoop, env: &HashMap<String, String>) -> String {
        let start = self.expr(&l.start, env);
        let end = self.expr(&l.end, env);
        let init = self.expr(&l.init, env);
        let iv = self.fresh("i");
        let av = self.fresh("a");
        let mut inner = env.clone();
        inner.insert(l.index.clone(), iv.clone());
        inner.insert(l.acc.clone(), av.clone());
        let step = self.expr(&l.step, &inner);
        format!(
            "_prism_loop({}, {}, lambda: {}, lambda {}, {}: {}, {}, fuel)",
            start, end, init, iv, av, step, l.max_steps
        )
    }

    fn emit_cast(&mut self, target: &str, inner: &VExpr, env: &HashMap<String, String>) -> String {
        let ty = match target {
            "to-u8" => Ty::U8,
            "to-u16" => Ty::U16,
            "to-u32" => Ty::U32,
            "to-u64" => Ty::U64,
            "to-i32" => Ty::I32,
            "to-i64" => Ty::I64,
            "to-f64" => Ty::F64,
            _ => Ty::U32,
        };
        format!("_prism_cast({}, '{}')", self.expr(inner, env), ty_key(&ty))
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
            BinOp::And => format!("(({}) and ({}))", lc, rc),
            BinOp::Or => format!("(({}) or ({}))", lc, rc),
            BinOp::Eq => format!("(({}) == ({}))", lc, rc),
            BinOp::Ne => format!("(({}) != ({}))", lc, rc),
            BinOp::Lt => format!("(({}) < ({}))", lc, rc),
            BinOp::Le => format!("(({}) <= ({}))", lc, rc),
            BinOp::Gt => format!("(({}) > ({}))", lc, rc),
            BinOp::Ge => format!("(({}) >= ({}))", lc, rc),
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                let ty = e.ty.clone().or_else(|| l.ty.clone()).unwrap_or(Ty::U32);
                let sym = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    _ => "/",
                };
                format!("_prism_bin('{}', {}, {}, '{}')", sym, lc, rc, ty_key(&ty))
            }
        }
    }
}
