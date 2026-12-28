//! Best-effort index of `--lib-dir` exports for actionable diagnostics (v0.5).
//!
//! Only regular `.prism` files whose canonical path stays inside the canonical
//! `--lib-dir` are read. Missing directories, unreadable or broken library
//! files are ignored so callers keep their previous generic hints.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::ast::{Func, Type};
use crate::diagnostics::DiagMode;
use crate::lel_path::canonical_lib_dir;
use crate::lexer;
use crate::parser;

/// Hard cap for a library file scanned by the index (bytes).
const MAX_INDEX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct IndexedFn {
    pub lib: String,
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub cap: String,
}

#[derive(Clone, Debug)]
pub(crate) struct IndexedLib {
    pub name: String,
    pub fns: Vec<IndexedFn>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LibIndex {
    pub(crate) libs: Vec<IndexedLib>,
}

fn cap_of(f: &Func) -> String {
    f.caps
        .first()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "none".to_string())
}

/// `name(t1, t2) -> ret [cap cap]` without parameter names.
pub(crate) fn format_sig(name: &str, params: &[Type], ret: Type, cap: &str) -> String {
    let ps: Vec<&str> = params.iter().map(|t| t.as_str()).collect();
    format!(
        "{}({}) -> {} [cap {}]",
        name,
        ps.join(", "),
        ret.as_str(),
        cap
    )
}

pub(crate) fn sig_of(f: &IndexedFn) -> String {
    let types: Vec<Type> = f.params.iter().map(|(_, t)| *t).collect();
    format_sig(&f.name, &types, f.ret, &f.cap)
}

pub(crate) fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn parse_lib(path: &Path) -> Option<IndexedLib> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_INDEX_FILE_BYTES {
        return None;
    }
    let src = fs::read_to_string(path).ok()?;
    let lexed = lexer::lex(&src);
    if !lexed.errors.is_empty() {
        return None;
    }
    let (module, perrs) = parser::parse(&lexed.tokens);
    if !perrs.is_empty() {
        return None;
    }
    let decl = module.lib.as_ref()?;
    if decl.name.is_empty() || decl.name.len() > 64 {
        return None;
    }
    let lib = decl.name.clone();
    let exports: HashSet<&str> = decl.exports.iter().map(|s| s.as_str()).collect();
    let mut fns: Vec<IndexedFn> = module
        .functions
        .iter()
        .filter(|f| exports.contains(f.name.as_str()))
        .map(|f| IndexedFn {
            lib: lib.clone(),
            name: f.name.clone(),
            params: f.params.iter().map(|p| (p.name.clone(), p.ty)).collect(),
            ret: f.ret,
            cap: cap_of(f),
        })
        .collect();
    fns.sort_by(|a, b| a.name.cmp(&b.name));
    Some(IndexedLib { name: lib, fns })
}

impl LibIndex {
    pub(crate) fn build(lib_dir: Option<&Path>) -> Self {
        let Some(dir) = lib_dir else {
            return Self::default();
        };
        let Ok(canon) = canonical_lib_dir(dir) else {
            return Self::default();
        };
        let Ok(entries) = fs::read_dir(&canon) else {
            return Self::default();
        };
        let mut libs: Vec<IndexedLib> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("prism") {
                continue;
            }
            let Ok(real) = fs::canonicalize(&path) else {
                continue;
            };
            if !real.starts_with(&canon) {
                continue;
            }
            if let Some(lib) = parse_lib(&real) {
                if seen.insert(lib.name.clone()) {
                    libs.push(lib);
                }
            }
        }
        libs.sort_by(|a, b| a.name.cmp(&b.name));
        LibIndex { libs }
    }

    pub(crate) fn exact_exports<'a>(&'a self, name: &'a str) -> Vec<&'a IndexedFn> {
        let mut out = Vec::new();
        for lib in &self.libs {
            for f in &lib.fns {
                if f.name == name {
                    out.push(f);
                }
            }
        }
        out
    }

    pub(crate) fn closest_in<'a>(
        &'a self,
        name: &str,
        only_lib: Option<&str>,
    ) -> Option<(&'a IndexedFn, usize)> {
        let mut best: Option<(&IndexedFn, usize)> = None;
        for lib in &self.libs {
            if only_lib.is_some_and(|wanted| wanted != lib.name) {
                continue;
            }
            for f in &lib.fns {
                let dist = levenshtein(name, &f.name);
                if dist == 0 || dist > 2 {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((bf, bd)) => {
                        dist < bd
                            || (dist == bd
                                && (f.name.as_str(), f.lib.as_str())
                                    < (bf.name.as_str(), bf.lib.as_str()))
                    }
                };
                if better {
                    best = Some((f, dist));
                }
            }
        }
        best
    }

    /// Catalog helpers whose parameter types exactly match the actual argument types.
    pub(crate) fn alternatives_for_types(
        &self,
        called: &str,
        arg_types: &[Type],
        mode: DiagMode,
    ) -> Option<String> {
        let mut found: Vec<&IndexedFn> = Vec::new();
        for lib in &self.libs {
            for f in &lib.fns {
                if f.name == called || f.params.len() != arg_types.len() {
                    continue;
                }
                if f.params.iter().zip(arg_types).all(|((_, pt), at)| pt == at) {
                    found.push(f);
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        found.sort_by(|a, b| {
            let da = levenshtein(called, &a.name);
            let db = levenshtein(called, &b.name);
            (da, a.name.as_str(), a.lib.as_str()).cmp(&(db, b.name.as_str(), b.lib.as_str()))
        });
        let listed: Vec<String> = found
            .iter()
            .take(3)
            .map(|f| {
                if mode.is_compact() {
                    format!("{} ({})", sig_of(f), f.lib)
                } else {
                    format!("{} (library '{}')", sig_of(f), f.lib)
                }
            })
            .collect();
        Some(listed.join(", "))
    }
}

/// Built-in forms that are sometimes mistaken for catalog functions.
pub(crate) fn builtin_form_hint(name: &str, mode: DiagMode) -> Option<String> {
    if name == "to_f64" || name == "to-f64" {
        if mode.is_compact() {
            return Some(
                "(to-f64 x) is a built-in form, not a library function; call it directly without (use ...) or (call ...)."
                    .to_string(),
            );
        }
        return Some(format!(
            "'{}' is not a library function: (to-f64 x) is a built-in Prism-IR form. Write (to-f64 x) directly in the function body without (use ...) or (call ...).",
            name
        ));
    }
    None
}
