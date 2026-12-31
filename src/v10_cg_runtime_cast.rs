//! Cast and division helpers for generated v1.0 Rust runtime.

pub const RUNTIME_CAST: &str = r#"
fn prism_trunc_f64(x: f64) -> Result<f64, PrismError> {
    if x.is_nan() || x.is_infinite() {
        return Err(PrismError::Overflow);
    }
    Ok(x - (x % 1.0))
}

fn prism_f64_bits_u64(x: f64) -> Result<u64, PrismError> {
    let t = prism_trunc_f64(x)?;
    if t < 0.0 || t >= 18446744073709551616.0 {
        return Err(PrismError::Overflow);
    }
    let mut rem = t;
    let mut out = 0u64;
    let mut bit = 1u64 << 63;
    let mut pow = 9223372036854775808.0f64;
    while bit > 0 {
        if rem >= pow {
            rem -= pow;
            out |= bit;
        }
        bit >>= 1;
        pow *= 0.5;
    }
    Ok(out)
}

pub fn prism_f64_to_u64(x: f64) -> Result<u64, PrismError> {
    prism_f64_bits_u64(x)
}

pub fn prism_f64_to_i64(x: f64) -> Result<i64, PrismError> {
    let t = prism_trunc_f64(x)?;
    if t < -9223372036854775808.0 || t >= 9223372036854775808.0 {
        return Err(PrismError::Overflow);
    }
    if t < 0.0 {
        let mag = prism_f64_bits_u64(-t)?;
        if mag == 9223372036854775808 {
            return Ok(i64::MIN);
        }
        let m = match i64::try_from(mag) {
            Ok(v) => v,
            Err(_) => return Err(PrismError::Overflow),
        };
        return Ok(-m);
    }
    let mag = prism_f64_bits_u64(t)?;
    match i64::try_from(mag) {
        Ok(v) => Ok(v),
        Err(_) => Err(PrismError::Overflow),
    }
}

fn prism_compact_to_f64(mant: u64) -> f64 {
    let mut r = 0.0f64;
    let mut bit = 1u64 << 52;
    while bit > 0 {
        r *= 2.0;
        if mant & bit != 0 {
            r += 1.0;
        }
        bit >>= 1;
    }
    r
}

pub fn prism_i64_to_f64(x: i64) -> f64 {
    let r = prism_u64_to_f64(x.unsigned_abs());
    if x < 0 { -r } else { r }
}

pub fn prism_u64_to_f64(u: u64) -> f64 {
    if u == 0 {
        return 0.0;
    }
    let mut n = 0u32;
    let mut t = u;
    while t > 0 {
        n += 1;
        t >>= 1;
    }
    let (mant, shift) = if n <= 53 {
        (u, 0u32)
    } else {
        let mut shift = n - 53;
        let mut mant = u >> shift;
        let round = (u >> (shift - 1)) & 1;
        let sticky = (u & ((1u64 << (shift - 1)) - 1)) != 0;
        if round == 1 && (sticky || (mant & 1) == 1) {
            mant += 1;
            if mant >= (1u64 << 53) {
                mant >>= 1;
                shift += 1;
            }
        }
        (mant, shift)
    };
    let mut r = prism_compact_to_f64(mant);
    let mut i = 0u32;
    while i < shift {
        r *= 2.0;
        i += 1;
    }
    r
}

pub fn prism_div_u8(a: u8, b: u8) -> Result<u8, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
pub fn prism_div_u16(a: u16, b: u16) -> Result<u16, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
pub fn prism_div_u32(a: u32, b: u32) -> Result<u32, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
pub fn prism_div_u64(a: u64, b: u64) -> Result<u64, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
pub fn prism_div_i32(a: i32, b: i32) -> Result<i32, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
pub fn prism_div_i64(a: i64, b: i64) -> Result<i64, PrismError> {
    if b == 0 { return Err(PrismError::DivisionByZero); }
    a.checked_div(b).ok_or(PrismError::Overflow)
}
"#;
