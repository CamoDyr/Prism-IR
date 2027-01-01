//! Expression/statement emitter for the Python backend (included by codegen_python.rs).

use super::PyGen;
use crate::ast::*;
use crate::codegen_python_util::{ind, py_literal, py_string_literal, py_var};
use crate::literals::truncate_node;

impl PyGen {
    pub(crate) fn fresh(&mut self, kind: &str) -> String {
        self.temp += 1;
        format!("__prism_{}{}", kind, self.temp)
    }

    fn assign(&self, out: &mut String, level: usize, target: &str, value: &str) {
        out.push_str(&format!("{}{} = {}\n", ind(level), target, value));
    }

    pub(crate) fn emit_value(
        &mut self,
        e: &Expr,
        target: &str,
        level: usize,
        env: &std::collections::HashMap<String, String>,
        out: &mut String,
    ) {
        match &e.kind {
            ExprKind::Lit(lit) => {
                let value = py_literal(lit, e.ty.unwrap_or(Type::I64));
                self.assign(out, level, target, &value);
            }
            ExprKind::Ident(name) => {
                let value = env.get(name).cloned().unwrap_or_else(|| py_var(name));
                self.assign(out, level, target, &value);
            }
            ExprKind::Let(bindings, body) => {
                let mut local = env.clone();
                for b in bindings {
                    let pv = py_var(&b.name);
                    self.emit_value(&b.init, &pv, level, &local, out);
                    local.insert(b.name.clone(), pv);
                }
                self.emit_value(body, target, level, &local, out);
            }
            ExprKind::If(cond, then_e, else_e) => {
                let c = self.fresh("cond");
                self.emit_value(cond, &c, level, env, out);
                out.push_str(&format!("{}if {}:\n", ind(level), c));
                self.emit_value(then_e, target, level + 1, env, out);
                out.push_str(&format!("{}else:\n", ind(level)));
                self.emit_value(else_e, target, level + 1, env, out);
            }
            ExprKind::Ret(inner) => {
                let tmp = self.fresh("ret");
                self.emit_value(inner, &tmp, level, env, out);
                out.push_str(&format!("{}return {}\n", ind(level), tmp));
            }
            ExprKind::Binary(op, l, r) => {
                let op = *op;
                if op.is_logic() {
                    let lhs = self.fresh("bool");
                    self.emit_value(l, &lhs, level, env, out);
                    if op == BinOp::And {
                        out.push_str(&format!("{}if {}:\n", ind(level), lhs));
                        self.emit_value(r, target, level + 1, env, out);
                        out.push_str(&format!("{}else:\n", ind(level)));
                        self.assign(out, level + 1, target, "False");
                    } else {
                        self.assign(out, level, target, &lhs);
                        out.push_str(&format!("{}if not {}:\n", ind(level), lhs));
                        self.emit_value(r, target, level + 1, env, out);
                    }
                    return;
                }
                let t1 = self.fresh("lhs");
                let t2 = self.fresh("rhs");
                self.emit_value(l, &t1, level, env, out);
                self.emit_value(r, &t2, level, env, out);
                if op.is_arith() {
                    let ty = l.ty.or(r.ty).unwrap_or(Type::I64);
                    if ty == Type::F64 {
                        let value = if op == BinOp::Div {
                            format!("__prism_fdiv({}, {})", t1, t2)
                        } else {
                            format!("({} {} {})", t1, op.symbol(), t2)
                        };
                        self.assign(out, level, target, &value);
                    } else {
                        let (helper, what) = match op {
                            BinOp::Add => ("__prism_add", "add"),
                            BinOp::Sub => ("__prism_sub", "sub"),
                            BinOp::Mul => ("__prism_mul", "mul"),
                            BinOp::Div => ("__prism_div", "div"),
                            _ => ("__prism_add", "add"),
                        };
                        let msg = format!(
                            "Prism-IR {} failure (overflow or division by zero): ({} {} {})",
                            what,
                            op.symbol(),
                            truncate_node(&l.canon),
                            truncate_node(&r.canon)
                        );
                        let value = format!(
                            "{}({}, {}, {}, {})",
                            helper,
                            t1,
                            t2,
                            py_string_literal(ty.as_str()),
                            py_string_literal(&msg)
                        );
                        self.assign(out, level, target, &value);
                    }
                } else {
                    let value = format!("({} {} {})", t1, op.symbol(), t2);
                    self.assign(out, level, target, &value);
                }
            }
            ExprKind::Not(inner) => {
                let t = self.fresh("not");
                self.emit_value(inner, &t, level, env, out);
                let value = format!("(not {})", t);
                self.assign(out, level, target, &value);
            }
            ExprKind::ToF64(inner) => {
                let t = self.fresh("num");
                self.emit_value(inner, &t, level, env, out);
                let value = format!("__prism_float({})", t);
                self.assign(out, level, target, &value);
            }
            ExprKind::ReadFile(arg) => {
                let t = self.fresh("path");
                self.emit_value(arg, &t, level, env, out);
                let value = format!("__prism_read_file({})", t);
                self.assign(out, level, target, &value);
            }
            ExprKind::FileExists(arg) => {
                let t = self.fresh("path");
                self.emit_value(arg, &t, level, env, out);
                let value = format!("__prism_file_exists({})", t);
                self.assign(out, level, target, &value);
            }
            ExprKind::WriteFile(path, content) => {
                let t1 = self.fresh("path");
                let t2 = self.fresh("content");
                self.emit_value(path, &t1, level, env, out);
                self.emit_value(content, &t2, level, env, out);
                let value = format!("__prism_write_file({}, {})", t1, t2);
                self.assign(out, level, target, &value);
            }
            ExprKind::AppendFile(path, content) => {
                let t1 = self.fresh("path");
                let t2 = self.fresh("content");
                self.emit_value(path, &t1, level, env, out);
                self.emit_value(content, &t2, level, env, out);
                let value = format!("__prism_append_file({}, {})", t1, t2);
                self.assign(out, level, target, &value);
            }
            ExprKind::Call(c) => {
                let fn_name = self.call_target(&c.name);
                let mut arg_vars = Vec::with_capacity(c.args.len());
                for arg in &c.args {
                    let t = self.fresh("arg");
                    self.emit_value(arg, &t, level, env, out);
                    arg_vars.push(t);
                }
                arg_vars.push("fuel".to_string());
                let value = format!("{}({})", fn_name, arg_vars.join(", "));
                self.assign(out, level, target, &value);
            }
            ExprKind::Loop(l) => {
                let start = self.fresh("start");
                let end = self.fresh("end");
                let span = self.fresh("span");
                self.emit_value(&l.start, &start, level, env, out);
                self.emit_value(&l.end, &end, level, env, out);
                let acc = py_var(&l.acc);
                out.push_str(&format!(
                    "{}_prism_fuel_charge(fuel, \"loop_bounded entry\")\n",
                    ind(level)
                ));
                out.push_str(&format!("{}{} = ({} - {})\n", ind(level), span, end, start));
                out.push_str(&format!(
                    "{}if {} > {}:\n{}    raise RuntimeError(\"Loop bound exceeded\")\n",
                    ind(level),
                    span,
                    l.max_steps,
                    ind(level)
                ));
                self.emit_value(&l.init, &acc, level, env, out);
                let idx = py_var(&l.index);
                out.push_str(&format!(
                    "{}for {} in __prism_range({}, {}):\n",
                    ind(level),
                    idx,
                    start,
                    end
                ));
                out.push_str(&format!(
                    "{}_prism_fuel_charge(fuel, \"loop_bounded iteration\")\n",
                    ind(level + 1)
                ));
                let mut step_env = env.clone();
                step_env.insert(l.index.clone(), idx);
                step_env.insert(l.acc.clone(), acc.clone());
                self.emit_value(&l.step, &acc, level + 1, &step_env, out);
                self.assign(out, level, target, &acc);
            }
        }
    }
}
