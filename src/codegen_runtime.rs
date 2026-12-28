//! Deterministic runtime bounds emitted for every Prism-IR program (v0.6 hardening).
//!
//! Every generated function takes `fuel: &mut u64` (default `100_000`), every loop
//! consumes fuel per iteration, and call nesting is limited to `max_call_depth = 64`.

pub(crate) const RUNTIME_LIMITS: &str = r#"pub const PRISM_DEFAULT_FUEL: u64 = 100_000;
pub const PRISM_MAX_CALL_DEPTH: u32 = 64;

thread_local! {
    static PRISM_CALL_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

struct PrismCallGuard;
impl PrismCallGuard {
    #[inline]
    fn enter() -> Self {
        PRISM_CALL_DEPTH.with(|cell| {
            let next = cell.get().saturating_add(1);
            assert!(
                next <= PRISM_MAX_CALL_DEPTH,
                "Prism-IR call depth exceeded (max_call_depth = 64)"
            );
            cell.set(next);
        });
        PrismCallGuard
    }
}
impl Drop for PrismCallGuard {
    fn drop(&mut self) {
        PRISM_CALL_DEPTH.with(|cell| cell.set(cell.get().saturating_sub(1)));
    }
}

#[inline]
fn prism_fuel_charge(fuel: &mut u64, site: &str) {
    assert!(*fuel > 0, "Prism-IR fuel exhausted at {}", site);
    *fuel -= 1;
}
"#;
