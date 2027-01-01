//! Shared rendering helpers for v1.0 Rust and Python code generators.

use crate::v10::ast::*;
use crate::v10::profile::Profile;

#[allow(clippy::only_used_in_recursion)]
pub fn rust_ty(ty: &Ty, profile: Profile) -> String {
    match ty {
        Ty::U8 => "u8".into(),
        Ty::U16 => "u16".into(),
        Ty::U32 => "u32".into(),
        Ty::U64 => "u64".into(),
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => {
            if profile.is_sw_gb() {
                "&'static str".into()
            } else {
                "std::borrow::Cow<'static, str>".into()
            }
        }
        Ty::Bytes { cap, .. } => {
            if profile.is_sw_gb() {
                format!("PrismBytes<{}>", cap)
            } else {
                "std::borrow::Cow<'static, [u8]>".into()
            }
        }
        Ty::Arr(elem, n) => {
            let e = rust_ty(elem, profile);
            format!("PrismArr<{}, {}>", e, n)
        }
        Ty::Never => "()".into(),
    }
}

pub fn int_ty_name(ty: &Ty) -> &'static str {
    match ty {
        Ty::U8 => "u8",
        Ty::U16 => "u16",
        Ty::U32 => "u32",
        Ty::U64 => "u64",
        Ty::I32 => "i32",
        Ty::I64 => "i64",
        Ty::F64 => "f64",
        _ => "u32",
    }
}

pub fn escape_rust_str(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

pub fn escape_py_str(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn bytes_values(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn rust_bytes_lit(bytes: &[u8], cap: usize) -> String {
    format!("PrismBytes::<{}>::new(&[{}])", cap, bytes_values(bytes))
}

fn canon_int(raw: &str) -> String {
    raw.parse::<i128>()
        .map(|v| v.to_string())
        .unwrap_or_else(|_| raw.to_string())
}

fn canon_float(raw: &str) -> String {
    raw.parse::<f64>()
        .map(|v| format!("{:?}", v))
        .unwrap_or_else(|_| raw.to_string())
}

pub fn rust_number(raw: &str, ty: &Ty) -> String {
    let is_float = raw.contains('.');
    let clean = if is_float {
        canon_float(raw)
    } else {
        canon_int(raw)
    };
    match ty {
        Ty::U8 => format!("{}u8", clean),
        Ty::U16 => format!("{}u16", clean),
        Ty::U32 => format!("{}u32", clean),
        Ty::U64 => format!("{}u64", clean),
        Ty::I32 => format!("{}i32", clean),
        Ty::I64 => format!("{}i64", clean),
        Ty::F64 => {
            if is_float {
                format!("{}f64", clean)
            } else {
                format!("{}.0f64", clean)
            }
        }
        Ty::Bool => clean,
        _ => clean,
    }
}

pub fn rust_lit(lit: &VLit, ty: &Ty, profile: Profile) -> String {
    match lit {
        VLit::Bool(b) => if *b { "true" } else { "false" }.into(),
        VLit::Str(s) => {
            if profile.is_sw_gb() {
                format!("\"{}\"", escape_rust_str(s))
            } else {
                format!("std::borrow::Cow::Borrowed(\"{}\")", escape_rust_str(s))
            }
        }
        VLit::Number(raw) => rust_number(raw, ty),
        VLit::Bytes(bytes) => {
            let cap = ty.bytes_cap().unwrap_or(bytes.len().max(1));
            if profile.is_sw_gb() {
                rust_bytes_lit(bytes, cap)
            } else {
                format!("prism_bytes_lit(&[{}])", bytes_values(bytes))
            }
        }
    }
}

pub fn rust_const(e: &VExpr, ty: &Ty, profile: Profile) -> Option<String> {
    match &e.kind {
        VExprKind::Lit(lit) => Some(rust_lit(lit, ty, profile)),
        VExprKind::Array(elems) => {
            let (elem_ty, n) = match ty {
                Ty::Arr(t, n) => (rust_ty(t, profile), *n),
                _ => return None,
            };
            let mut parts = Vec::new();
            for el in elems {
                parts.push(rust_const(el, elem_ty_ty(el, ty), profile)?);
            }
            Some(format!(
                "PrismArr::<{}, {}>::new(&[{}])",
                elem_ty,
                n,
                parts.join(", ")
            ))
        }
        VExprKind::ArrayCap(n, elems) => {
            let (elem_ty_str, elem_ty) = match ty {
                Ty::Arr(t, _) => (rust_ty(t, profile), t.as_ref()),
                _ => return None,
            };
            let mut parts = Vec::new();
            for el in elems {
                parts.push(rust_const(el, elem_ty, profile)?);
            }
            Some(format!(
                "PrismArr::<{}, {}>::new(&[{}])",
                elem_ty_str,
                n,
                parts.join(", ")
            ))
        }
        _ => None,
    }
}

fn elem_ty_ty<'a>(_e: &VExpr, ty: &'a Ty) -> &'a Ty {
    match ty {
        Ty::Arr(t, _) => t,
        _ => ty,
    }
}

pub fn py_default(ty: &Ty) -> String {
    match ty {
        Ty::F64 => "0.0".into(),
        Ty::Bool => "False".into(),
        Ty::Str => "''".into(),
        Ty::Bytes { .. } => "b''".into(),
        _ => "0".into(),
    }
}

pub fn py_lit(lit: &VLit, ty: &Ty) -> String {
    match lit {
        VLit::Bool(b) => if *b { "True" } else { "False" }.into(),
        VLit::Str(s) => format!("'{}'", escape_py_str(s)),
        VLit::Number(raw) => {
            if raw.contains('.') {
                canon_float(raw)
            } else if *ty == Ty::F64 {
                format!("{}.0", canon_int(raw))
            } else {
                canon_int(raw)
            }
        }
        VLit::Bytes(bytes) => format!("bytes([{}])", bytes_values(bytes)),
    }
}

pub fn py_const(e: &VExpr, ty: &Ty) -> Option<String> {
    match &e.kind {
        VExprKind::Lit(lit) => Some(py_lit(lit, ty)),
        VExprKind::Array(elems) => {
            let (elem_ty, n) = match ty {
                Ty::Arr(t, n) => (t.as_ref(), *n),
                _ => return None,
            };
            let mut parts = Vec::new();
            for el in elems {
                parts.push(py_const(el, elem_ty)?);
            }
            Some(format!(
                "_prism_array([{}], {}, {})",
                parts.join(", "),
                n,
                py_default(elem_ty)
            ))
        }
        VExprKind::ArrayCap(n, elems) => {
            let elem_ty = match ty {
                Ty::Arr(t, _) => t.as_ref(),
                _ => return None,
            };
            let mut parts = Vec::new();
            for el in elems {
                parts.push(py_const(el, elem_ty)?);
            }
            Some(format!(
                "_prism_array([{}], {}, {})",
                parts.join(", "),
                n,
                py_default(elem_ty)
            ))
        }
        _ => None,
    }
}

pub fn ty_key(ty: &Ty) -> &'static str {
    int_ty_name(ty)
}
