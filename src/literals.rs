//! Literal validation/rendering, escaping, node truncation, reserved names.

use crate::ast::{LitKind, Literal, Type};

pub fn truncate_node(s: &str) -> String {
    if s.chars().count() <= 120 {
        return s.to_string();
    }
    let mut out: String = s.chars().take(117).collect();
    out.push_str("...");
    out
}

pub fn escape_rust_string(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn rust_string_literal(s: &str) -> String {
    format!("\"{}\"", escape_rust_string(s))
}

/// Canonical Prism source spelling of a decoded string value.
pub fn prism_string_literal(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn int_fits(raw: &str, ty: Type) -> Result<(), String> {
    let ok = match ty {
        Type::U32 => raw
            .parse::<i128>()
            .is_ok_and(|v| (0..=4_294_967_295).contains(&v)),
        Type::I64 => raw
            .parse::<i128>()
            .is_ok_and(|v| (-9_223_372_036_854_775_808..=9_223_372_036_854_775_807).contains(&v)),
        Type::F64 => raw.parse::<f64>().is_ok_and(f64::is_finite),
        other => {
            return Err(format!(
                "integer literal {} cannot be used where {} is expected",
                raw,
                other.as_str()
            ))
        }
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "integer literal {} is out of range for {}",
            raw,
            ty.as_str()
        ))
    }
}

pub fn float_fits(raw: &str) -> Result<(), String> {
    if raw.parse::<f64>().is_ok_and(f64::is_finite) {
        Ok(())
    } else {
        Err(format!("float literal {} is out of range for f64", raw))
    }
}

pub fn validate_literal(lit: &Literal, ty: Type) -> Result<(), String> {
    match &lit.kind {
        LitKind::Number(raw) if raw.contains('.') => {
            if ty != Type::F64 {
                return Err(format!(
                    "float literal {} cannot be used where {} is expected",
                    raw,
                    ty.as_str()
                ));
            }
            float_fits(raw)
        }
        LitKind::Number(raw) => int_fits(raw, ty),
        LitKind::Bool(_) if ty == Type::Bool => Ok(()),
        LitKind::Bool(_) => Err(format!(
            "boolean literal {} cannot be used where {} is expected",
            lit.text,
            ty.as_str()
        )),
        LitKind::Str(_) if ty == Type::Str => Ok(()),
        LitKind::Str(_) => Err(format!(
            "string literal {} cannot be used where {} is expected",
            lit.text,
            ty.as_str()
        )),
    }
}

/// Render a validated literal as Rust source for the given target type.
pub fn render_literal(lit: &Literal, ty: Type) -> String {
    match &lit.kind {
        LitKind::Number(raw) if ty == Type::F64 => match raw.parse::<f64>() {
            Ok(v) => format!("{:?}", v),
            Err(_) => raw.clone(),
        },
        LitKind::Number(raw) => match (ty, raw.parse::<i128>()) {
            (Type::U32, Ok(v)) => format!("{}u32", v),
            (Type::I64, Ok(v)) => format!("{}i64", v),
            _ => raw.clone(),
        },
        LitKind::Bool(b) => b.to_string(),
        LitKind::Str(s) => format!("std::borrow::Cow::Borrowed({})", rust_string_literal(s)),
    }
}

pub fn is_reserved(name: &str) -> bool {
    if name.starts_with("__prism_") {
        return true;
    }
    matches!(
        name,
        "fuel"
            | "_PrismCallGuard"
            | "_PrismExamplesTest"
            | "result"
            | "unsafe"
            | "_"
            | "as"
            | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "use"
            | "where"
            | "while"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_literals_for_target_types() {
        let int = Literal {
            kind: LitKind::Number("7".into()),
            text: "7".into(),
            line: 1,
            col: 1,
        };
        assert_eq!(render_literal(&int, Type::U32), "7u32");
        assert_eq!(render_literal(&int, Type::I64), "7i64");
        assert_eq!(render_literal(&int, Type::F64), "7.0");
        assert!(validate_literal(&int, Type::Bool).is_err());
        let s = Literal {
            kind: LitKind::Str("a\"b\n".into()),
            text: "\"a\\\"b\\n\"".into(),
            line: 1,
            col: 1,
        };
        assert_eq!(
            render_literal(&s, Type::Str),
            "std::borrow::Cow::Borrowed(\"a\\\"b\\n\")"
        );
        assert_eq!(prism_string_literal("x\ty"), "\"x\\ty\"");
    }

    #[test]
    fn validates_ranges_and_reserved_names() {
        let lit = |raw: &str| Literal {
            kind: LitKind::Number(raw.into()),
            text: raw.into(),
            line: 1,
            col: 1,
        };
        assert!(validate_literal(&lit("4294967295"), Type::U32).is_ok());
        assert!(validate_literal(&lit("4294967296"), Type::U32).is_err());
        assert!(validate_literal(&lit("-1"), Type::U32).is_err());
        assert!(validate_literal(&lit("-9223372036854775808"), Type::I64).is_ok());
        assert!(validate_literal(&lit("9223372036854775808"), Type::I64).is_err());
        assert!(validate_literal(&lit("1.5"), Type::U32).is_err());
        assert!(is_reserved("result"));
        assert!(is_reserved("yield"));
        assert!(!is_reserved("accuracy"));
        assert_eq!(truncate_node(&"x".repeat(130)).chars().count(), 120);
        assert_eq!(escape_rust_string("a\"b\\c\t"), "a\\\"b\\\\c\\t");
    }
}
