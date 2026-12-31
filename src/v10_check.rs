//! Type checker, taint analysis, call-graph and rule reporting for v1.0.

use std::collections::HashMap;

use crate::diagnostics::Diagnostic;
use crate::explain::{CapabilityRow, ContractRow};
use crate::rules::RuleTrace;
use crate::v10::ast::*;
use crate::v10::profile::Profile;

#[path = "v10_check_cycles.rs"]
mod cycles;
#[path = "v10_entry.rs"]
mod entry;
pub use entry::{check_source, explain_source};

#[path = "v10_expr.rs"]
mod expr;
#[path = "v10_ops.rs"]
mod ops;

#[derive(Clone, Debug)]
pub struct FuncSig {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub cap: String,
    pub is_imported: bool,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VarInfo {
    pub ty: Ty,
    pub taint: bool,
}

pub struct Checker {
    pub profile: Profile,
    pub sigs: HashMap<String, FuncSig>,
    pub diags: Vec<Diagnostic>,
    pub edges: HashMap<String, Vec<String>>,
    pub current_fn: String,
    pub current_cap: String,
    pub current_ret: Ty,
    pub in_contract: bool,
    pub taint: crate::v10::taint::TaintSummary,
}

pub struct Checked {
    pub profile: Profile,
    pub module: VModule,
    pub functions: usize,
    pub tests: usize,
    pub rules: Vec<RuleTrace>,
    pub capabilities: Vec<CapabilityRow>,
    pub contracts: Vec<ContractRow>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Checker {
    fn diag(
        &mut self,
        code: &str,
        node: &str,
        line: usize,
        col: usize,
        msg: impl Into<String>,
        hint: impl Into<String>,
    ) {
        self.diags
            .push(Diagnostic::new(code, node, line, col, msg, hint));
    }

    fn add_edge(&mut self, callee: &str) {
        if !callee.is_empty() {
            self.edges
                .entry(self.current_fn.clone())
                .or_default()
                .push(callee.to_string());
        }
    }

    fn check_func(&mut self, f: &mut VFunc) {
        self.current_fn = f.name.clone();
        self.current_ret = f.ret.clone();
        self.in_contract = false;
        let cap = f.cap.clone().unwrap_or_else(|| "none".into());
        if f.cap.is_none() {
            self.diag(
                "E_CAP_MISSING",
                &f.name,
                f.cap_line,
                f.cap_col,
                "Missing (cap ...) clause",
                "Declare (cap none) or the required capability.",
            );
        }
        if !matches!(cap.as_str(), "none" | "fs_read" | "fs_write") {
            self.diag(
                "E_CAP_UNKNOWN",
                &cap,
                f.cap_line,
                f.cap_col,
                format!("Unknown capability '{}'", cap),
                "Use none, fs_read, or fs_write.",
            );
        }
        if self.profile.is_sw_gb() && cap != "none" {
            self.diag(
                "E_SW_GB_CAP",
                &cap,
                f.cap_line,
                f.cap_col,
                format!("Capability '{}' is forbidden in sw-gb", cap),
                "Only (cap none) is allowed in sw-gb.",
            );
        }
        self.current_cap = cap;
        if self.profile.is_sw_gb() && (f.pres.is_empty() || f.posts.is_empty()) {
            self.diag(
                "E_SW_GB_CONTRACT",
                &f.name,
                f.line,
                f.col,
                "sw-gb functions require explicit (pre ...) and (post ...) clauses",
                "Add at least one pre and one post clause.",
            );
        }
        if !self.profile.is_sw_gb() {
            if f.pres.is_empty() {
                self.diag(
                    "E_PRE_MISSING",
                    &f.name,
                    f.line,
                    f.col,
                    "Missing (pre ...) clause",
                    "Add at least one pre clause.",
                );
            }
            if f.posts.is_empty() {
                self.diag(
                    "E_POST_MISSING",
                    &f.name,
                    f.line,
                    f.col,
                    "Missing (post ...) clause",
                    "Add at least one post clause.",
                );
            }
        }
        let mut scope: HashMap<String, VarInfo> = HashMap::new();
        for (idx, p) in f.params.iter().enumerate() {
            if scope.contains_key(&p.name) {
                self.diag(
                    "E_DUPLICATE_BINDING",
                    &p.name,
                    p.line,
                    p.col,
                    format!("Duplicate parameter '{}'", p.name),
                    "Use unique parameter names.",
                );
            }
            let tainted = self
                .taint
                .params
                .get(&f.name)
                .and_then(|v| v.get(idx))
                .copied()
                .unwrap_or(false);
            scope.insert(
                p.name.clone(),
                VarInfo {
                    ty: p.ty.clone(),
                    taint: tainted,
                },
            );
        }
        self.in_contract = true;
        for c in &mut f.pres {
            let ty = self.check_expr(&mut c.expr, Some(&Ty::Bool), &mut scope, false);
            if ty != Ty::Bool && ty != Ty::Never {
                self.diag(
                    "E_CONTRACT_TYPE",
                    "pre",
                    c.line,
                    c.col,
                    "Precondition must have type bool",
                    "Use a bool expression.",
                );
            }
        }
        let mut post_scope = scope.clone();
        post_scope.insert(
            "result".into(),
            VarInfo {
                ty: f.ret.clone(),
                taint: false,
            },
        );
        for c in &mut f.posts {
            let ty = self.check_expr(&mut c.expr, Some(&Ty::Bool), &mut post_scope, false);
            if ty != Ty::Bool && ty != Ty::Never {
                self.diag(
                    "E_CONTRACT_TYPE",
                    "post",
                    c.line,
                    c.col,
                    "Postcondition must have type bool",
                    "Use a bool expression.",
                );
            }
        }
        self.in_contract = false;
        self.check_examples(f, &scope);
        let mut body_scope = scope;
        let ty = self.check_expr(&mut f.body, Some(&f.ret), &mut body_scope, false);
        if ty != f.ret && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                &f.name,
                f.body.line,
                f.body.col,
                format!(
                    "Function '{}' body has type {}, expected {}",
                    f.name,
                    ty.label(),
                    f.ret.label()
                ),
                "Return the declared type or use an explicit cast.",
            );
        }
    }

    fn check_examples(&mut self, f: &mut VFunc, params: &HashMap<String, VarInfo>) {
        for ex in &mut f.examples {
            let mut used = Vec::new();
            for (name, val) in &mut ex.args {
                let Some(p) = params.get(name) else {
                    self.diag(
                        "E_EXAMPLE",
                        name,
                        ex.line,
                        ex.col,
                        format!("Example references unknown parameter '{}'", name),
                        "Use parameter names declared by the function.",
                    );
                    let _ = self.check_expr(val, None, &mut HashMap::new(), false);
                    continue;
                };
                used.push(name.clone());
                let mut empty = HashMap::new();
                let ty = self.check_expr(val, Some(&p.ty), &mut empty, false);
                if ty != p.ty && ty != Ty::Never {
                    self.diag(
                        "E_TYPE",
                        name,
                        val.line,
                        val.col,
                        format!(
                            "Example argument '{}' has type {}, expected {}",
                            name,
                            ty.label(),
                            p.ty.label()
                        ),
                        "Use a literal matching the parameter type.",
                    );
                }
            }
            if used.len() != f.params.len() {
                self.diag(
                    "E_EXAMPLE",
                    &f.name,
                    ex.line,
                    ex.col,
                    "Example lists the wrong number of parameters",
                    "Provide every function parameter once.",
                );
            }
            let mut empty = HashMap::new();
            let ety = self.check_expr(&mut ex.expected, Some(&f.ret), &mut empty, false);
            if ety != f.ret && ety != Ty::Never {
                self.diag(
                    "E_TYPE",
                    &f.name,
                    ex.expected.line,
                    ex.expected.col,
                    format!(
                        "Example expected type {} does not match return type {}",
                        ety.label(),
                        f.ret.label()
                    ),
                    "Use a literal of the return type.",
                );
            }
        }
    }
}
