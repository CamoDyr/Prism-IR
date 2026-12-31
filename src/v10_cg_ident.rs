//! Safe Rust identifier mangling for v1.0 code generation.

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
        && !name.starts_with("prism_")
        && !name.starts_with("Prism")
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
