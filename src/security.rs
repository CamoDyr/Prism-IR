//! Capability audit: exactly one clause per function, whitelist {none, fs_read, fs_write}.

use crate::ast::Module;
use crate::diagnostics::Diagnostic;

pub fn check(module: &Module) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for f in &module.functions {
        if f.caps.is_empty() {
            diags.push(Diagnostic::new(
                "E_CAP_MISSING",
                &format!("fn {}", f.name),
                f.line,
                f.col,
                format!("Function '{}' is missing a (cap ...) clause", f.name),
                "Add exactly one capability clause such as (cap none) before the body.",
            ));
            continue;
        }
        for extra in f.caps.iter().skip(1) {
            diags.push(Diagnostic::new(
                "E_CAP_DUPLICATE",
                &extra.node,
                extra.line,
                extra.col,
                "Duplicate (cap ...) clause",
                "Declare exactly one capability clause per function: none, fs_read, or fs_write.",
            ));
        }
        let cap = &f.caps[0];
        match cap.name.as_str() {
            "none" | "fs_read" | "fs_write" => {}
            other => diags.push(Diagnostic::new(
                "E_CAP_UNKNOWN",
                &cap.node,
                cap.line,
                cap.col,
                format!("Unknown capability '{}'", other),
                "Use one of: none, fs_read, fs_write.",
            )),
        }
    }
    diags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn caps_for(src: &str) -> Vec<Diagnostic> {
        let r = lex(src);
        let (m, d) = parse(&r.tokens);
        assert!(d.is_empty(), "{:?}", d);
        check(&m)
    }

    #[test]
    fn classifies_capabilities() {
        let base = |cap: &str| {
            format!(
                "(fn f ((x u32)) -> u32 (cap {}) (pre true) (post true) (example (x 1) => 1) x)",
                cap
            )
        };
        assert!(caps_for(&base("none")).is_empty());
        assert!(caps_for(&base("fs_read")).is_empty());
        assert!(caps_for(&base("fs_write")).is_empty());
        let d = caps_for(&base("teleport"));
        assert_eq!(d[0].code, "E_CAP_UNKNOWN");
    }

    #[test]
    fn reports_missing_and_duplicate_caps() {
        let missing = "(fn f ((x u32)) -> u32 (pre true) (post true) (example (x 1) => 1) x)";
        assert_eq!(caps_for(missing)[0].code, "E_CAP_MISSING");
        let dup = "(fn f ((x u32)) -> u32 (cap none) (cap none) (pre true) (post true) (example (x 1) => 1) x)";
        let d = caps_for(dup);
        assert_eq!(d[0].code, "E_CAP_DUPLICATE");
    }
}
