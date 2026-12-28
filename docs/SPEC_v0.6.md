# Prism-IR v0.6 — Compiler Hardening, Transparency, Fuel and Sandbox Limits

This document extends the normative v0.1–v0.4.1 specs. The input S-expression syntax
is **unchanged**, so existing 3B/7B/14B model outputs remain syntactically valid.

## 1. Deterministic verification report (`prism explain`, `prism audit --trace`)

```text
prism explain <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>]
prism audit --trace <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>]
```

Default output is readable Markdown; `--format json` / `--json` emits deterministic JSON
(schema `prism.explain/1`, sorted diagnostics, stable ordering, LF newlines, no timestamps).
The report contains:

- **Requested capabilities** per module/function: declared `(cap ...)`, allowed I/O forms,
  actual I/O forms used in the body, and verdict.
- **Contracts**: every `pre`/`post` classified as `STATIC_PROVEN` (conservative interval/
  type-domain/three-valued analysis, including pre-refined bounds) or `RUNTIME_CHECKED`
  (runtime assert remains emitted in generated Rust as defense in depth).
- **Trace of all 22 safety rules** (`R01..R22`) with category, status and evidence:
  lexical/syntax/scope/type checks, contract purity, capabilities/lattice, loop purity,
  recursion freedom, LEL isolation, safe Rust emission, taint/memory quotas, fuel/depth,
  deterministic manifest hashes, zero dependencies/line budget and deterministic emission.
- **Resource bounds** summary and SHA-256 hashes (source, generated Rust, manifest).

On compilation error the report is still deterministic (`status: error`), lists sorted
diagnostics and marks rules `blocked`; CLI exit code is `1` (usage/IO follow v0.1 rules).

## 2. Fuel metering and call depth (`Fuel Metering`)

Every generated user Rust function (main module and LEL library modules) takes an extra
parameter `fuel: &mut u64`:

```rust
pub fn accuracy(hits: u32, total: u32, fuel: &mut u64) -> f64 { ... }
```

- Default fuel per call chain: `PRISM_DEFAULT_FUEL = 100_000` (generated example tests start
  each example with a fresh `fuel = 100_000`).
- Every function entry charges 1 fuel; every `loop_bounded` charges 1 at entry and 1 per
  iteration, before evaluating the step expression.
- Exhaustion panics deterministically: `Prism-IR fuel exhausted at <site>`.
- Call depth is limited by `PRISM_MAX_CALL_DEPTH = 64` through a safe RAII guard
  (`PrismCallGuard`) using `std::cell::Cell` in a thread-local (no `unsafe`); exceeding it
  panics with `Prism-IR call depth exceeded (max_call_depth = 64)`.
- Calls in generated Rust pass `fuel` through automatically. Static recursion rejection
  (`E_RECURSION`) is unchanged; the runtime depth guard is an independent second line.

## 3. Sandbox memory limits and I/O taint

Runtime helpers emitted for sandbox file operations enforce:

- **Single file cap**: `1_048_576` bytes (1 MiB) for `write-file`, `append-file` (existing
  size + appended bytes) and `read-file` (oversized read returns `""`).
- **Total write budget**: `5_242_880` bytes (5 MiB) per execution thread/process across
  successful `write-file`/`append-file` calls; exceeding calls return `false` without writing.
- Failures stay panic-free (`false`/empty string), paths remain sandbox-canonicalized.

Static taint analysis (`E_TAINT_PATH`) in `prism check`:

- I/O taint source: any value returned by `read-file` (external untrusted data).
- Taint propagates through `let`, `if` branches, calls (including function return values and
  tainted arguments passed into parameters) across functions and LEL modules.
- Sinks: path arguments of `read-file`, `file-exists`, `write-file`, `append-file`.
  Direct, let-bound, or call-propagated `read-file` data used as a path is rejected with
  `E_TAINT_PATH`.
- Reading external data as file *content* is allowed; literal paths and contract-bounded
  path parameters used by existing v18/LEL patterns remain accepted and runtime-sandboxed.

## 5. Python backend (`prism build --target python`)

`prism build <file.prism> -o <out.py> --target python [--lib-dir <dir>]` emits a single
self-contained Python 3 file using only the standard library (`math`, `pathlib`, `unittest`);
`--target rust` remains the default and unchanged. The manifest stays schema `1.1` with the
generated output hash in `rust_sha256` and library SHA-256 entries.

The Python backend preserves v0.6 semantics:

- every user function takes `fuel: list[int]`; generated example tests start fresh
  `fuel = [100_000]`; function entry, `loop_bounded` entry and every loop iteration charge fuel
  and raise deterministic `RuntimeError("Prism-IR fuel exhausted at ...")`;
- `_PrismCallGuard` limits call depth to `max_call_depth = 64` and raises
  `RuntimeError("Prism-IR call depth exceeded (max_call_depth = 64)")`;
- integer `+ - * /` on `u32`/`i64` are range-checked with Rust-compatible truncating division
  and deterministic `Prism-IR <op> failure (...)` RuntimeErrors; `f64` follows IEEE-754
  (including division by zero -> inf/NaN);
- `pre`/`post` contracts are Python `assert`s before/after the body (early `(ret ...)` is
  wrapped so postconditions still run);
- sandbox helpers use `./sandbox` with canonicalization/symlink-escape checks, 1 MiB file
  cap (`1_048_576`), 5 MiB total write cap (`5_242_880`), oversized read rejection, and
  path-taint checks at compile time (`E_TAINT_PATH`);
- LEL library modules become prefixed global Python functions with cross-module calls
  resolved; `(example ...)` clauses generate `unittest` tests (`python out.py` or
  `python -m unittest`).
- `tests/v06_python_backend.rs` covers CLI/manifest, generation, fuel, call depth, sandbox
  quotas/escape, checked arithmetic/contracts and LEL; `training/test_python_backend_replay.py`
  cross-validates RUST vs Python PASS/FAIL on saved `judge_results/*.json` programs and
  reports build/run timing speedups.

## 6. Verification

Existing v0.1–v0.5 tests remain passing (with call signature expectations updated for the
new `fuel` parameter). New `tests/v06_hardening.rs` and `tests/v06_explain.rs` cover:
deterministic JSON/Markdown reports, 22-rule trace, static vs runtime contract classes,
adversarial infinite recursion, fuel exhaustion, call depth 64/65 boundary, single-file and
total-write quotas, read cap, and tainted path direct/let/call propagation.
