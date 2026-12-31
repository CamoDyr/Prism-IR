//! Runtime support emitted for v1.0 Rust targets (no_std-safe base).

pub const RUNTIME_BASE: &str = r#"
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrismError {
    Overflow,
    DivisionByZero,
    FuelExhausted,
    DepthExceeded,
    Precondition,
    Postcondition,
    LoopBound,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrismArr<T, const N: usize> {
    pub data: [T; N],
    pub len: u32,
}

impl<T: Copy + Default, const N: usize> PrismArr<T, N> {
    pub fn new(values: &[T]) -> Self {
        let mut data = [T::default(); N];
        let mut i = 0usize;
        while i < values.len() && i < N {
            data[i] = values[i];
            i = i.saturating_add(1);
        }
        let len = match u32::try_from(i) {
            Ok(v) => v,
            Err(_) => 0,
        };
        Self { data, len }
    }

    pub fn get_or(&self, idx: u32, default: T) -> T {
        if idx < self.len {
            if let Ok(i) = usize::try_from(idx) {
                if i < N {
                    return self.data[i];
                }
            }
        }
        default
    }

    pub fn set_or(&self, idx: u32, val: T) -> Self {
        let mut out = *self;
        if let Ok(i) = usize::try_from(idx) {
            if i < N {
                if idx < self.len {
                    out.data[i] = val;
                } else if idx == self.len {
                    let n_u32 = match u32::try_from(N) {
                        Ok(v) => v,
                        Err(_) => 0,
                    };
                    if self.len < n_u32 {
                        out.data[i] = val;
                        out.len = match self.len.checked_add(1) {
                            Some(v) => v,
                            None => self.len,
                        };
                    }
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrismBytes<const N: usize> {
    pub data: [u8; N],
    pub len: u32,
}

impl<const N: usize> PrismBytes<N> {
    pub fn new(values: &[u8]) -> Self {
        let mut data = [0u8; N];
        let mut i = 0usize;
        while i < values.len() && i < N {
            data[i] = values[i];
            i = i.saturating_add(1);
        }
        let len = match u32::try_from(i) {
            Ok(v) => v,
            Err(_) => 0,
        };
        Self { data, len }
    }

    pub fn get_or(&self, idx: u32, default: u8) -> u8 {
        if idx < self.len {
            if let Ok(i) = usize::try_from(idx) {
                if i < N {
                    return self.data[i];
                }
            }
        }
        default
    }
}

pub fn prism_charge(fuel: &mut u64, n: u64) -> Result<(), PrismError> {
    if *fuel < n {
        *fuel = 0;
        return Err(PrismError::FuelExhausted);
    }
    *fuel -= n;
    Ok(())
}

pub fn prism_map<T: Copy + Default, U: Copy + Default, const N: usize, F>(
    a: PrismArr<T, N>,
    mut f: F,
    fuel: &mut u64,
) -> Result<PrismArr<U, N>, PrismError>
where
    F: FnMut(T, &mut u64) -> Result<U, PrismError>,
{
    prism_charge(fuel, 1)?;
    let mut data = [U::default(); N];
    let mut i = 0u32;
    while i < a.len {
        prism_charge(fuel, 1)?;
        let idx = match usize::try_from(i) {
            Ok(v) => v,
            Err(_) => return Err(PrismError::Overflow),
        };
        if idx >= N {
            return Err(PrismError::Overflow);
        }
        data[idx] = f(a.data[idx], fuel)?;
        i = match i.checked_add(1) {
            Some(v) => v,
            None => return Err(PrismError::Overflow),
        };
    }
    Ok(PrismArr { data, len: a.len })
}

pub fn prism_filter<T: Copy + Default, const N: usize, F>(
    a: PrismArr<T, N>,
    mut p: F,
    fuel: &mut u64,
) -> Result<PrismArr<T, N>, PrismError>
where
    F: FnMut(T, &mut u64) -> Result<bool, PrismError>,
{
    prism_charge(fuel, 1)?;
    let mut data = [T::default(); N];
    let mut out_len = 0u32;
    let mut i = 0u32;
    while i < a.len {
        prism_charge(fuel, 1)?;
        let idx = match usize::try_from(i) {
            Ok(v) => v,
            Err(_) => return Err(PrismError::Overflow),
        };
        if idx >= N {
            return Err(PrismError::Overflow);
        }
        let keep = p(a.data[idx], fuel)?;
        if keep {
            let oi = match usize::try_from(out_len) {
                Ok(v) => v,
                Err(_) => return Err(PrismError::Overflow),
            };
            if oi >= N {
                return Err(PrismError::Overflow);
            }
            data[oi] = a.data[idx];
            out_len = match out_len.checked_add(1) {
                Some(v) => v,
                None => return Err(PrismError::Overflow),
            };
        }
        i = match i.checked_add(1) {
            Some(v) => v,
            None => return Err(PrismError::Overflow),
        };
    }
    Ok(PrismArr { data, len: out_len })
}

pub fn prism_fold<T: Copy, A: Copy, const N: usize, F>(
    mut acc: A,
    a: PrismArr<T, N>,
    mut f: F,
    fuel: &mut u64,
) -> Result<A, PrismError>
where
    F: FnMut(A, T, &mut u64) -> Result<A, PrismError>,
{
    prism_charge(fuel, 1)?;
    let mut i = 0u32;
    while i < a.len {
        prism_charge(fuel, 1)?;
        let idx = match usize::try_from(i) {
            Ok(v) => v,
            Err(_) => return Err(PrismError::Overflow),
        };
        if idx >= N {
            return Err(PrismError::Overflow);
        }
        acc = f(acc, a.data[idx], fuel)?;
        i = match i.checked_add(1) {
            Some(v) => v,
            None => return Err(PrismError::Overflow),
        };
    }
    Ok(acc)
}
"#;
