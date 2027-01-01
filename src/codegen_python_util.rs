//! Shared helpers/literals for the Python backend.

use crate::ast::*;

pub(crate) fn ind(level: usize) -> String {
    "    ".repeat(level)
}

pub(crate) fn py_reserved(name: &str) -> bool {
    if name.starts_with("_prism_") || name.starts_with("__prism_") || name.starts_with("prism_") {
        return true;
    }
    matches!(
        name,
        "False"
            | "None"
            | "True"
            | "and"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "del"
            | "elif"
            | "else"
            | "except"
            | "finally"
            | "for"
            | "from"
            | "global"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "nonlocal"
            | "not"
            | "or"
            | "pass"
            | "raise"
            | "return"
            | "try"
            | "while"
            | "with"
            | "yield"
            | "math"
            | "os"
            | "sys"
            | "tempfile"
            | "pathlib"
            | "unittest"
            | "RuntimeError"
            | "AssertionError"
            | "ValueError"
            | "Exception"
            | "abs"
            | "float"
            | "range"
            | "len"
            | "str"
            | "int"
            | "bool"
            | "open"
            | "print"
            | "list"
            | "dict"
            | "set"
            | "tuple"
            | "type"
            | "super"
            | "_PrismCallGuard"
            | "_PrismExamplesTest"
            | "prism_read_file"
            | "prism_write_file"
            | "prism_append_file"
            | "prism_file_exists"
            | "prism_sandbox_path"
            | "prism_sandbox_root"
    )
}

pub(crate) fn py_var(name: &str) -> String {
    format!("p_{}", name)
}

pub(crate) fn py_string_literal(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) > 0x7e => {
                let cp = c as u32;
                if cp <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", cp));
                } else {
                    out.push_str(&format!("\\U{:08x}", cp));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn py_literal(lit: &Literal, ty: Type) -> String {
    match &lit.kind {
        LitKind::Number(raw) if ty == Type::F64 => match raw.parse::<f64>() {
            Ok(v) => format!("{:?}", v),
            Err(_) => raw.clone(),
        },
        LitKind::Number(raw) => match raw.parse::<i128>() {
            Ok(v) => v.to_string(),
            Err(_) => raw.clone(),
        },
        LitKind::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        LitKind::Str(s) => py_string_literal(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_literal_escaping_is_deterministic() {
        assert_eq!(
            py_literal(
                &Literal {
                    kind: LitKind::Str("a\"b\n".into()),
                    text: String::new(),
                    line: 1,
                    col: 1
                },
                Type::Str
            ),
            "\"a\\\"b\\n\""
        );
        assert_eq!(
            py_literal(
                &Literal {
                    kind: LitKind::Number("7".into()),
                    text: String::new(),
                    line: 1,
                    col: 1
                },
                Type::U32
            ),
            "7"
        );
    }
}
