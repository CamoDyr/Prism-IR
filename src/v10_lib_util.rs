//! Small helpers for LEL library loading and diagnostics.

use crate::diagnostics::Diagnostic;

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

pub(super) fn prefix(lib: &str, name: &str) -> String {
    format!("{}__{}", lib.replace('-', "_"), name)
}
