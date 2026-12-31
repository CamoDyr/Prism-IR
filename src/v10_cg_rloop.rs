//! Rust emission for bounded loops (v1.0).

use std::collections::HashMap;

use crate::v10::ast::VLoop;
use crate::v10::cg::rust::RustGen;
use crate::v10::cg::util::rust_ty;

impl RustGen {
    pub(crate) fn emit_loop(&mut self, l: &VLoop, env: &HashMap<String, String>) -> String {
        let start = self.expr(&l.start, env);
        let end = self.expr(&l.end, env);
        let init = self.expr(&l.init, env);
        let startv = self.fresh("start");
        let endv = self.fresh("end");
        let span = self.fresh("span");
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
            "{{ let {startv}: {it} = {start}; let {endv}: {it} = {end}; let {span}: i128 = i128::from({endv}) - i128::from({startv}); if {span} > {max}i128 {{ return Err(PrismError::LoopBound); }} let mut {idx}: {it} = {startv}; let mut {acc}: {at} = {init}; prism_charge(fuel, 1)?; while {idx} < {endv} {{ prism_charge(fuel, 1)?; let {next}: {at} = {step}; {acc} = {next}; {idx} = match {idx}.checked_add(1) {{ Some(v) => v, None => return Err(PrismError::Overflow) }}; }} {acc} }}",
            max = l.max_steps,
        )
    }
}
