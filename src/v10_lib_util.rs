//! Small helpers for LEL library loading and diagnostics.

use std::collections::{HashMap, HashSet};

use crate::diagnostics::Diagnostic;
use crate::v10::ast::{VFunc, VLibraryInfo};

pub(super) fn lib_diag(code: &str, node: &str, msg: String, hint: &str) -> Diagnostic {
    Diagnostic::new(code, node, 1, 1, msg, hint)
}

pub(super) fn valid_lib_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !name.contains("..")
}

pub(super) fn library_infos(
    order: &[String],
    origins: &[String],
    sources: &HashMap<String, String>,
    exports: &HashMap<String, Vec<String>>,
) -> Vec<VLibraryInfo> {
    let mut libraries: Vec<VLibraryInfo> = order
        .iter()
        .filter(|lib| origins.iter().any(|origin| origin == *lib))
        .map(|lib| VLibraryInfo {
            name: lib.clone(),
            file_name: format!("{}.prism", lib),
            source_sha256: sources.get(lib).cloned().unwrap_or_default(),
            exports: exports.get(lib).cloned().unwrap_or_default(),
        })
        .collect();
    libraries.sort_by(|a, b| a.name.cmp(&b.name));
    libraries
}

pub(super) fn retain_functions(
    all: Vec<VFunc>,
    origins: Vec<String>,
    keep: &HashSet<String>,
) -> (Vec<VFunc>, Vec<String>) {
    all.into_iter()
        .zip(origins)
        .filter(|(f, _)| keep.contains(&f.name))
        .unzip()
}

pub(super) fn import_status(
    exports: &HashMap<String, Vec<String>>,
    cache: &HashMap<String, Vec<VFunc>>,
    lib: &str,
    name: &str,
) -> (bool, bool) {
    let exported = exports
        .get(lib)
        .is_some_and(|values| values.iter().any(|value| value.as_str() == name));
    let defined = cache
        .get(lib)
        .is_some_and(|funcs| funcs.iter().any(|func| func.name == prefix(lib, name)));
    (exported, defined)
}

pub(super) fn prefix(lib: &str, name: &str) -> String {
    format!("{}__{}", lib.replace('-', "_"), name)
}
