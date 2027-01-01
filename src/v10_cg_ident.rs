//! Safe Rust identifier mangling for v1.0 code generation.

use std::collections::HashSet;

pub const RUNTIME_NAMES: &[&str] = &[
    "fuel",
    "depth",
    "result",
    "prism_charge",
    "prism_panic",
    "prism_map",
    "prism_filter",
    "prism_fold",
    "prism_read_file",
    "prism_write_file",
    "prism_file_exists",
    "prism_bytes_lit",
    "prism_bytes_len",
    "prism_bytes_get_or",
    "prism_trunc_f64",
    "prism_f64_bits_u64",
    "prism_u64_bits_f64",
    "prism_f64_to_u64",
    "prism_f64_to_i64",
    "prism_u64_to_f64",
    "prism_i64_to_f64",
    "prism_div_u8",
    "prism_div_u16",
    "prism_div_u32",
    "prism_div_u64",
    "prism_div_i32",
    "prism_div_i64",
    "PrismError",
    "PrismArr",
    "PrismBytes",
    "__prism_test_fuel",
];

pub fn runtime_names() -> HashSet<String> {
    RUNTIME_NAMES.iter().map(|s| s.to_string()).collect()
}

fn hex_bytes(s: &str) -> String {
    s.bytes().map(|b| format!("{:02x}", b)).collect()
}

fn is_rust_reserved(name: &str) -> bool {
    const RESERVED: &str = "as async await break const continue crate dyn else enum extern \
        false fn for if impl in let loop match mod move mut pub ref return self Self static \
        struct super trait true type unsafe use where while abstract become box do final \
        macro override priv typeof unsized virtual yield try gen _ u8 u16 u32 u64 u128 i8 \
        i16 i32 i64 i128 usize isize f32 f64 bool char str";
    RESERVED.split_whitespace().any(|k| k == name)
}

fn is_plain_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    match bytes.next() {
        Some(b) if b.is_ascii_alphabetic() || b == b'_' => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn rust_public_ident(name: &str) -> String {
    if is_plain_ident(name)
        && !is_rust_reserved(name)
        && name != "fuel"
        && !name.starts_with("prism_")
        && !name.starts_with("Prism")
        && !name.starts_with("PRISM_")
        && !name.starts_with("_prism_")
        && !name.starts_with("__prism_")
    {
        name.to_string()
    } else {
        format!("prism_fn_{}", hex_bytes(name))
    }
}

pub fn ident_part(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if ch == '_' {
            out.push_str("__");
        } else {
            out.push_str(&format!("_x{:x}_", ch as u32));
        }
    }
    out
}
