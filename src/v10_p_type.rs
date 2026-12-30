//! Type-expression parser for v1.0 profiles.

use crate::v10::ast::Ty;
use crate::v10::lex::TokKind;
use crate::v10::parse::Parser;
use crate::v10::profile::{MAX_ARRAY_LEN, MAX_BYTES_CAP};

impl<'a> Parser<'a> {
    pub(crate) fn parse_type(&mut self) -> Ty {
        let Some(tok) = self.peek() else {
            self.err(
                "E_SYNTAX",
                "type",
                1,
                1,
                "Missing type",
                "Specify a valid Prism-IR type.",
            );
            return Ty::U32;
        };
        let (line, col) = (tok.line, tok.col);
        match &tok.kind {
            TokKind::Atom(s) => {
                let s = s.clone();
                self.bump();
                if s == "bytes" {
                    if self.profile.is_sw_gb() {
                        self.err(
                            "E_BYTES_CAP",
                            "bytes",
                            line,
                            col,
                            "Bare bytes is forbidden in sw-gb; use (bytes N)",
                            "Write an explicit capacity such as (bytes 8).",
                        );
                        return Ty::Bytes {
                            cap: 1,
                            explicit: false,
                        };
                    }
                    return Ty::Bytes {
                        cap: MAX_BYTES_CAP,
                        explicit: false,
                    };
                }
                if s == "str" {
                    if self.profile.is_sw_gb() {
                        self.err(
                            "E_SW_GB_TYPE",
                            "str",
                            line,
                            col,
                            "str is forbidden in sw-gb",
                            "Use (bytes N) with b\"...\" literals instead of str.",
                        );
                    }
                    return Ty::Str;
                }
                if let Some(ty) = Ty::from_scalar_name(&s) {
                    return ty;
                }
                self.err(
                    "E_TYPE",
                    &s,
                    line,
                    col,
                    format!("Unknown type '{}'", s),
                    "Use u8/u16/u32/u64/i32/i64/f64/bool/str, (bytes N), or (arr T N).",
                );
                Ty::U32
            }
            TokKind::LParen => {
                let _ = self.expect_open("type");
                let head = match self.peek().map(|t| &t.kind) {
                    Some(TokKind::Atom(s)) => s.clone(),
                    _ => {
                        self.err(
                            "E_TYPE",
                            "type",
                            line,
                            col,
                            "Expected type constructor",
                            "Use (arr T N) or (bytes N).",
                        );
                        self.skip_to_close();
                        self.expect_close("type");
                        return Ty::U32;
                    }
                };
                self.bump();
                if head == "bytes" {
                    let n = self.parse_cap_usize("E_BYTES_CAP", "byte capacity", 1, MAX_BYTES_CAP);
                    self.expect_close("bytes type");
                    return Ty::Bytes {
                        cap: n.unwrap_or(1),
                        explicit: true,
                    };
                }
                if head == "arr" {
                    let elem = self.parse_type();
                    let n = self.parse_cap_usize("E_ARRAY_LEN", "array capacity", 1, MAX_ARRAY_LEN);
                    self.expect_close("array type");
                    if matches!(elem, Ty::Arr(_, _)) {
                        self.err(
                            "E_ARRAY_NESTED",
                            "arr",
                            line,
                            col,
                            "Nested arrays are forbidden",
                            "Use only one-dimensional scalar arrays: (arr T N).",
                        );
                    } else if !elem.is_scalar() {
                        self.err(
                            "E_ARRAY_ELEM",
                            "arr",
                            line,
                            col,
                            format!("Array element type {} is not scalar", elem.label()),
                            "Array elements must be u8/u16/u32/u64/i32/i64/f64/bool.",
                        );
                    }
                    return Ty::Arr(Box::new(elem), n.unwrap_or(1));
                }
                self.err(
                    "E_TYPE",
                    &head,
                    line,
                    col,
                    format!("Unknown parameterized type '{}'", head),
                    "Only (arr T N) and (bytes N) are supported.",
                );
                self.skip_to_close();
                self.expect_close("type");
                Ty::U32
            }
            _ => {
                self.bump();
                self.err(
                    "E_TYPE",
                    "type",
                    line,
                    col,
                    "Expected a type",
                    "Specify a type such as u32 or (arr u8 8).",
                );
                Ty::U32
            }
        }
    }

    fn parse_cap_usize(&mut self, code: &str, what: &str, min: usize, max: usize) -> Option<usize> {
        let Some(tok) = self.peek() else {
            self.err(
                code,
                what,
                1,
                1,
                format!("Missing {}", what),
                format!("Use a literal integer in {}..={}.", min, max),
            );
            return None;
        };
        let (line, col) = (tok.line, tok.col);
        if let TokKind::Atom(s) = &tok.kind {
            let parsed = s.parse::<usize>().ok().filter(|v| *v >= min && *v <= max);
            let raw = s.clone();
            self.bump();
            if let Some(v) = parsed {
                return Some(v);
            }
            self.err(
                code,
                &raw,
                line,
                col,
                format!("Invalid {} '{}': expected {}..={}", what, raw, min, max),
                format!("Use a literal integer in {}..={}.", min, max),
            );
            return None;
        }
        self.err(
            code,
            what,
            line,
            col,
            format!("{} must be a literal integer", what),
            format!("Use a literal integer in {}..={}.", min, max),
        );
        self.bump();
        None
    }
}
