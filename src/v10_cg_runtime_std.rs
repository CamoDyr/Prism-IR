//! Standard-library v10 Rust runtime additions (deterministic panics, bytes).
//!
//! Filesystem helpers are emitted from the shared legacy/v1.0 fragments in
//! `codegen_fs` (see `v10_cg_rust`), so both profiles enforce the same sandbox,
//! protected-path, quota, bounded-read, and atomic-write rules.

pub const RUNTIME_STD: &str = r#"
pub fn prism_panic(e: PrismError) -> ! {
    match e {
        PrismError::Overflow => panic!("Prism-IR overflow"),
        PrismError::DivisionByZero => panic!("Prism-IR division by zero"),
        PrismError::FuelExhausted => panic!("Prism-IR fuel exhausted"),
        PrismError::DepthExceeded => panic!("Prism-IR call depth exceeded"),
        PrismError::Precondition => panic!("Prism-IR precondition failed"),
        PrismError::Postcondition => panic!("Prism-IR postcondition failed"),
        PrismError::LoopBound => panic!("Loop bound exceeded"),
    }
}

pub fn prism_bytes_lit<const N: usize>(v: &'static [u8; N]) -> std::borrow::Cow<'static, [u8]> {
    std::borrow::Cow::Borrowed(v)
}

pub fn prism_bytes_len(b: &[u8]) -> u32 {
    match u32::try_from(b.len()) {
        Ok(v) => v,
        Err(_) => 0,
    }
}

pub fn prism_bytes_get_or(b: &[u8], idx: u32, default: u8) -> u8 {
    match usize::try_from(idx) {
        Ok(i) => match b.get(i) {
            Some(v) => *v,
            None => default,
        },
        Err(_) => default,
    }
}
"#;
