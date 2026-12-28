//! Actionable hint builders on top of the `--lib-dir` export index.

use super::lib_index::{builtin_form_hint, levenshtein, sig_of, IndexedFn, LibIndex};
use crate::diagnostics::DiagMode;

impl LibIndex {
    /// Hint for `E_UNKNOWN_FN` inside a `(call name ...)` expression.
    pub(crate) fn unknown_call_hint(&self, name: &str, mode: DiagMode) -> Option<String> {
        if let Some(h) = builtin_form_hint(name, mode) {
            return Some(h);
        }
        if let Some(f) = self.exact_exports(name).first() {
            if mode.is_compact() {
                return Some(format!(
                    "use (use \"{}\" ({})); {}",
                    f.lib,
                    f.name,
                    sig_of(f)
                ));
            }
            return Some(format!(
                "'{}' is exported by library '{}' ({}); add (use \"{}\" ({})) before the first (fn ...), then call it as (call {} ...).",
                name, f.lib, sig_of(f), f.lib, f.name, f.name
            ));
        }
        self.closest_in(name, None).map(|(f, dist)| {
            if mode.is_compact() {
                return format!(
                    "did you mean '{}' from \"{}\"? use (use \"{}\" ({})); {}",
                    f.name,
                    f.lib,
                    f.lib,
                    f.name,
                    sig_of(f)
                );
            }
            format!(
                "Unknown function '{}': did you mean '{}' from library '{}' ({}; edit distance {})? Import it with (use \"{}\" ({})) before calling.",
                name, f.name, f.lib, sig_of(f), dist, f.lib, f.name
            )
        })
    }

    /// Hint for `E_IMPORT` when an imported name is not defined in `target_lib`.
    pub(crate) fn import_hint(
        &self,
        target_lib: &str,
        name: &str,
        mode: DiagMode,
    ) -> Option<String> {
        if let Some(h) = builtin_form_hint(name, mode) {
            return Some(h);
        }
        let exact = self.exact_exports(name);
        let others: Vec<&IndexedFn> = exact
            .iter()
            .copied()
            .filter(|f| f.lib != target_lib)
            .collect();
        if let Some(f) = others.first() {
            if mode.is_compact() {
                let extra = if others.len() > 1 {
                    let names: Vec<&str> = others[1..].iter().map(|x| x.lib.as_str()).collect();
                    format!("; also in {}", names.join(", "))
                } else {
                    String::new()
                };
                return Some(format!(
                    "'{}' is not in \"{}\": use (use \"{}\" ({})); {}{}",
                    name,
                    target_lib,
                    f.lib,
                    f.name,
                    sig_of(f),
                    extra
                ));
            }
            let extra = if others.len() > 1 {
                let names: Vec<&str> = others[1..].iter().map(|x| x.lib.as_str()).collect();
                format!(" Also exported by: {}.", names.join(", "))
            } else {
                String::new()
            };
            return Some(format!(
                "'{}' is not in library '{}': library '{}' exports it as {}. Import it with (use \"{}\" ({})) and remove it from the '{}' import.{}",
                name,
                target_lib,
                f.lib,
                sig_of(f),
                f.lib,
                f.name,
                target_lib,
                extra
            ));
        }
        if let Some((f, dist)) = self.closest_in(name, Some(target_lib)) {
            if mode.is_compact() {
                return Some(format!(
                    "did you mean '{}'? use (use \"{}\" ({})); {}",
                    f.name,
                    target_lib,
                    f.name,
                    sig_of(f)
                ));
            }
            return Some(format!(
                "Check the spelling in library '{}': did you mean '{}' ({}, edit distance {})? Use (use \"{}\" ({})) and call it as (call {} ...).",
                target_lib, f.name, sig_of(f), dist, target_lib, f.name, f.name
            ));
        }
        self.closest_in(name, None).map(|(f, dist)| {
            if mode.is_compact() {
                return format!(
                    "did you mean '{}' from \"{}\"? use (use \"{}\" ({})); {}",
                    f.name,
                    f.lib,
                    f.lib,
                    f.name,
                    sig_of(f)
                );
            }
            format!(
                "No close export in library '{}'; did you mean '{}' from library '{}' ({}, edit distance {})? Use (use \"{}\" ({})) and call it as (call {} ...).",
                target_lib, f.name, f.lib, sig_of(f), dist, f.lib, f.name, f.name
            )
        })
    }

    /// Hint for `E_IMPORT` when a name is private in `target_lib` but exported elsewhere.
    pub(crate) fn not_exported_hint(
        &self,
        target_lib: &str,
        name: &str,
        mode: DiagMode,
    ) -> Option<String> {
        if let Some(h) = builtin_form_hint(name, mode) {
            return Some(h);
        }
        let exact = self.exact_exports(name);
        let f = exact.iter().copied().find(|f| f.lib != target_lib)?;
        if mode.is_compact() {
            return Some(format!(
                "'{}' is private in \"{}\": use (use \"{}\" ({})); {}",
                name,
                target_lib,
                f.lib,
                f.name,
                sig_of(f)
            ));
        }
        Some(format!(
            "'{}' is private in library '{}' but exported by '{}' ({}); import it from '{}' with (use \"{}\" ({})) instead.",
            name, target_lib, f.lib, sig_of(f), f.lib, f.lib, f.name
        ))
    }
}

/// Closest known function name from an arbitrary candidate set (local or imported).
pub(crate) fn closest_name<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
    mode: DiagMode,
) -> Option<String> {
    let mut best: Option<(&'a str, usize)> = None;
    for cand in candidates {
        let dist = levenshtein(name, cand);
        if dist == 0 || dist > 2 {
            continue;
        }
        let better = match best {
            None => true,
            Some((b, bd)) => dist < bd || (dist == bd && cand < b),
        };
        if better {
            best = Some((cand, dist));
        }
    }
    best.map(|(cand, dist)| {
        if mode.is_compact() {
            return format!("did you mean '{}'?", cand);
        }
        format!(
            "Unknown function '{}': did you mean '{}' (edit distance {})? Check the spelling, or import a catalog helper with (use ...).",
            name, cand, dist
        )
    })
}
