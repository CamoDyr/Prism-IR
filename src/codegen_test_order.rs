//! Deterministic serialization for generated Rust example tests (Round 6 R2/R3).
//!
//! Python `unittest` runs test methods sequentially in alphabetical order; Rust libtest runs
//! generated `#[test]` functions in parallel by default and in an implementation-defined
//! order. A shared `./sandbox` and a process-global write quota only match between backends
//! if Rust tests are executed one at a time in the same order. Every generated `mod tests`
//! embeds a turn-based gate indexed by the same sort key Python uses. Filtered libtest
//! invocations (an extra positional filter or `--exact <name>`) fall back to a plain mutex
//! so selecting one test never waits for a test that was filtered out.

use std::collections::HashSet;

use crate::ast::Func;

pub(crate) fn python_test_key(name: &str) -> String {
    if crate::codegen_python_util::py_reserved(name) {
        format!("prism_fn_{}", name)
    } else {
        name.to_string()
    }
}

/// Return `(declaration_index, unique_key)` sorted by the Python unittest method name.
pub(crate) fn ordered_test_keys(functions: &[Func]) -> Vec<(usize, String)> {
    let mut used: HashSet<String> = HashSet::new();
    let mut keys: Vec<(usize, String)> = Vec::with_capacity(functions.len());
    for (index, function) in functions.iter().enumerate() {
        let base = python_test_key(&function.name);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !used.insert(candidate.clone()) {
            candidate = format!("{}_{}", base, suffix);
            suffix += 1;
        }
        keys.push((index, candidate));
    }
    keys.sort_by(|a, b| {
        let left = format!("test_{}_examples", a.1);
        let right = format!("test_{}_examples", b.1);
        left.cmp(&right)
    });
    keys
}

pub(crate) const TEST_ORDER_RUNTIME: &str = r#"    static PRISM_TEST_TURN: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
    static PRISM_TEST_COND: std::sync::Condvar = std::sync::Condvar::new();
    static PRISM_TEST_FILTER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    struct PrismTestOrder {
        ordered: bool,
        _filtered: Option<std::sync::MutexGuard<'static, ()>>,
    }
    impl Drop for PrismTestOrder {
        fn drop(&mut self) {
            if self.ordered {
                let mut turn = PRISM_TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
                *turn += 1;
                PRISM_TEST_COND.notify_all();
            }
        }
    }
    fn prism_test_order(index: usize) -> PrismTestOrder {
        let filtered = std::env::args_os()
            .skip(1)
            .any(|arg| !arg.to_string_lossy().starts_with('-'));
        if filtered {
            let guard = PRISM_TEST_FILTER_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            return PrismTestOrder {
                ordered: false,
                _filtered: Some(guard),
            };
        }
        let mut turn = PRISM_TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        while *turn != index {
            turn = PRISM_TEST_COND.wait(turn).unwrap_or_else(|e| e.into_inner());
        }
        drop(turn);
        PrismTestOrder {
            ordered: true,
            _filtered: None,
        }
    }
"#;
