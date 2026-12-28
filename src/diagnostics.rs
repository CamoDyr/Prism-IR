//! Machine-readable diagnostics and JSON emission (no external crates).

/// Hint style. `Full` is for humans/MCP; `Compact` keeps LLM repair prompts small.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DiagMode {
    #[default]
    Full,
    Compact,
}

impl DiagMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "full" => Some(DiagMode::Full),
            "compact" => Some(DiagMode::Compact),
            _ => None,
        }
    }

    pub fn is_compact(self) -> bool {
        matches!(self, DiagMode::Compact)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub node: String,
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub hint: String,
}

impl Diagnostic {
    pub fn new(
        code: &str,
        node: &str,
        line: usize,
        col: usize,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        DiagnosisBuilder::build(code, node, line, col, message.into(), hint.into())
    }
}

struct DiagnosisBuilder;

impl DiagnosisBuilder {
    fn build(
        code: &str,
        node: &str,
        line: usize,
        col: usize,
        message: String,
        hint: String,
    ) -> Diagnostic {
        Diagnostic {
            code: code.to_string(),
            node: if node.is_empty() {
                "<empty>".to_string()
            } else {
                node.to_string()
            },
            line: line.max(1),
            col: col.max(1),
            message,
            hint,
        }
    }
}

/// Sort diagnostics by `(line, col, code)` then message/node for determinism.
pub fn sort_diagnostics(errors: &mut [Diagnostic]) {
    errors.sort_by(|a, b| {
        (a.line, a.col, &a.code, &a.message, &a.node)
            .cmp(&(b.line, b.col, &b.code, &b.message, &b.node))
    });
}

/// Escape a string for inclusion inside JSON double quotes.
pub fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn error_object(e: &Diagnostic) -> String {
    format!(
        "{{\"code\":\"{}\",\"node\":\"{}\",\"line\":{},\"col\":{},\"message\":\"{}\",\"hint\":\"{}\"}}",
        json_escape(&e.code),
        json_escape(&e.node),
        e.line,
        e.col,
        json_escape(&e.message),
        json_escape(&e.hint)
    )
}

pub fn error_json(errors: &[Diagnostic]) -> String {
    let mut sorted: Vec<Diagnostic> = errors.to_vec();
    sort_diagnostics(&mut sorted);
    let items: Vec<String> = sorted.iter().map(error_object).collect();
    format!("{{\"status\":\"error\",\"errors\":[{}]}}", items.join(","))
}

pub fn check_ok_json(functions: usize) -> String {
    format!("{{\"status\":\"ok\",\"functions\":{}}}", functions)
}

pub fn build_ok_json(output: &str, manifest: &str, functions: usize) -> String {
    format!(
        "{{\"status\":\"ok\",\"output\":\"{}\",\"manifest\":\"{}\",\"functions\":{}}}",
        json_escape(output),
        json_escape(manifest),
        functions
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_json_strings() {
        assert_eq!(
            json_escape("a\"b\\c\nd\re\tf\u{1}"),
            "a\\\"b\\\\c\\nd\\re\\tf\\u0001"
        );
    }

    #[test]
    fn sorts_and_formats_error_json() {
        let mut errs = vec![
            Diagnostic::new("E_TYPE", "b", 3, 5, "m2", "h2"),
            Diagnostic::new("E_LEX", "a", 1, 2, "m1", "h1"),
            Diagnostic::new("E_LEX", "c", 1, 2, "m0", "h0"),
        ];
        sort_diagnostics(&mut errs);
        assert_eq!(errs[0].node, "c");
        assert_eq!(errs[1].node, "a");
        assert_eq!(errs[2].node, "b");
        let json = error_json(&errs);
        assert!(json.starts_with("{\"status\":\"error\",\"errors\":["));
        assert!(json.contains("\"code\":\"E_LEX\""));
        assert_eq!(check_ok_json(2), "{\"status\":\"ok\",\"functions\":2}");
        assert!(build_ok_json("o.rs", "o.rs.manifest.json", 1)
            .contains("\"manifest\":\"o.rs.manifest.json\""));
    }
}
