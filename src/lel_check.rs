//! Cross-module semantic checks for LEL libraries and imports.

use std::collections::HashMap;

use crate::ast::*;
use crate::calls::{self, FnSig};
use crate::diagnostics::{DiagMode, Diagnostic};
use crate::lel::Program;
use crate::lib_index::LibIndex;
use crate::loop_check::contains_loop;
use crate::security;
use crate::types;

#[allow(clippy::too_many_arguments)]
fn build_imports(
    idx: usize,
    module: &Module,
    lib_by_name: &HashMap<String, usize>,
    fn_indices: &[HashMap<String, usize>],
    local_sigs: &[HashMap<String, FnSig>],
) -> (HashMap<String, FnSig>, HashMap<String, (usize, usize)>) {
    let mut sigs = HashMap::new();
    let mut callees: HashMap<String, (usize, usize)> = module
        .functions
        .iter()
        .enumerate()
        .map(|(fi, f)| (f.name.clone(), (idx, fi)))
        .collect();
    for b in &module.imports {
        let Some(&tm) = lib_by_name.get(&b.lib) else {
            continue;
        };
        let Some(&tf) = fn_indices[tm].get(&b.name) else {
            continue;
        };
        if let Some(sig) = local_sigs[tm].get(&b.name) {
            sigs.insert(b.alias.clone(), sig.clone());
            callees.insert(b.alias.clone(), (tm, tf));
        }
    }
    (sigs, callees)
}

pub(crate) fn check_program(
    program: &mut Program,
    index: Option<&LibIndex>,
    mode: DiagMode,
) -> Result<(), Vec<Diagnostic>> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    for l in &program.libs {
        diags.extend(security::check(&l.module));
    }
    diags.extend(security::check(&program.main));
    if !diags.is_empty() {
        return Err(diags);
    }
    let mcount = 1 + program.libs.len();
    let mut local_sigs: Vec<HashMap<String, FnSig>> = Vec::with_capacity(mcount);
    local_sigs.push(calls::signatures(&program.main));
    for l in &program.libs {
        local_sigs.push(calls::signatures(&l.module));
    }
    let mut lib_by_name = HashMap::new();
    let mut fn_indices: Vec<HashMap<String, usize>> = Vec::with_capacity(mcount);
    fn_indices.push(
        program
            .main
            .functions
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i))
            .collect(),
    );
    for (i, l) in program.libs.iter().enumerate() {
        lib_by_name.insert(l.name.clone(), i + 1);
        fn_indices.push(
            l.module
                .functions
                .iter()
                .enumerate()
                .map(|(j, f)| (f.name.clone(), j))
                .collect(),
        );
    }
    let mut import_sigs = Vec::with_capacity(mcount);
    let mut callees = Vec::with_capacity(mcount);
    let (m_sigs, m_callees) =
        build_imports(0, &program.main, &lib_by_name, &fn_indices, &local_sigs);
    import_sigs.push(m_sigs);
    callees.push(m_callees);
    for (i, l) in program.libs.iter().enumerate() {
        let (s, c) = build_imports(i + 1, &l.module, &lib_by_name, &fn_indices, &local_sigs);
        import_sigs.push(s);
        callees.push(c);
    }
    let mut has_loop: Vec<Vec<bool>> = vec![Vec::new(); mcount];
    has_loop[0] = program
        .main
        .functions
        .iter()
        .map(|f| contains_loop(&f.body))
        .collect();
    for (i, l) in program.libs.iter().enumerate() {
        has_loop[i + 1] = l
            .module
            .functions
            .iter()
            .map(|f| contains_loop(&f.body))
            .collect();
    }
    loop {
        let mut changed = false;
        for mi in 0..mcount {
            let funcs: &Vec<Func> = if mi == 0 {
                &program.main.functions
            } else {
                &program.libs[mi - 1].module.functions
            };
            for (fi, f) in funcs.iter().enumerate() {
                if has_loop[mi][fi] {
                    continue;
                }
                let mut calls = Vec::new();
                calls::collect_call_exprs(&f.body, &mut calls);
                for e in calls {
                    if let ExprKind::Call(c) = &e.kind {
                        if let Some(&(tm, tf)) = callees[mi].get(&c.name) {
                            if has_loop[tm].get(tf).copied().unwrap_or(false) {
                                has_loop[mi][fi] = true;
                                changed = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut import_loops: Vec<HashMap<String, bool>> = Vec::with_capacity(mcount);
    for mi in 0..mcount {
        let module = if mi == 0 {
            &program.main
        } else {
            &program.libs[mi - 1].module
        };
        let mut map = HashMap::new();
        for b in &module.imports {
            if let Some(&(tm, tf)) = callees[mi].get(&b.alias) {
                map.insert(
                    b.alias.clone(),
                    has_loop[tm].get(tf).copied().unwrap_or(false),
                );
            }
        }
        import_loops.push(map);
    }
    let mut all_diags = Vec::new();
    for mi in 0..mcount {
        let mut combined = local_sigs[mi].clone();
        for (k, v) in &import_sigs[mi] {
            combined.insert(k.clone(), v.clone());
        }
        let (call_diags, type_diags) = if mi == 0 {
            let cd = calls::check_with_imports(&program.main, &import_sigs[mi], &import_loops[mi]);
            let td = types::check_with_sigs_index(&mut program.main, &combined, index, mode);
            (cd, td)
        } else {
            let idx = mi - 1;
            let cd = calls::check_with_imports(
                &program.libs[idx].module,
                &import_sigs[mi],
                &import_loops[mi],
            );
            let td =
                types::check_with_sigs_index(&mut program.libs[idx].module, &combined, index, mode);
            (cd, td)
        };
        all_diags.extend(call_diags);
        all_diags.extend(type_diags);
    }
    if !all_diags.is_empty() {
        return Err(all_diags);
    }
    let taint_diags = crate::taint::check(program);
    if !taint_diags.is_empty() {
        return Err(taint_diags);
    }
    Ok(())
}
