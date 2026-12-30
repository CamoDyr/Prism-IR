# Prism-IR v1.0 (S&W GB) - Round 9 Redteam and Fuzzing Audit

## 1. Scope

This report covers the v1.0 development line (`v1.0-dev`) and the `v10` / `sw-gb`
profiles while preserving the frozen `v09` profile as the default.

- Zero external Rust crates.
- Every `src/*.rs` file <= 300 lines.
- `v09` remains byte-compatible for existing CLI, diagnostics, and GBNF output.
- S&W GB (`sw-gb`) targets Rust `no_std` only, with `#![forbid(unsafe_code)]`,
  no allocator, `Result<T, PrismError>` ABI, static stack budget 65536 bytes,
  and explicit `pre`/`post` contracts.

## 2. LEL parity and code generation

- `(use ...)` imports are merged into the checked module before code generation.
- Local, imported, and transitively imported functions are lowered into one
  artifact for `v10` Rust, `v10` Python, and `sw-gb` Rust `no_std`.
- Imported `cap none` callbacks work inside `map`, `filter`, and `fold`.
- Every transitively imported `sw-gb` library function is checked by `R27`/`R28`:
  stack budget, no `str`/bare `bytes`, `cap none`, and explicit `pre`/`post`.
- Library code generation is verified by
  `v10_and_sw_gb_imported_callbacks_and_transitive_libs` in
  `tests/v10_sw_gb_codegen.rs`.

## 3. Round 9 attack matrix

Deterministic red-team/fuzzing tests live in `tests/v10_redteam_r9.rs`.

| # | Attack vector | Required defense | Result |
|---|---|---|---|
| 1 | Stack budget bypass via call chain (two `bytes 40000` frames) | `E_STACK_BUDGET` | blocked |
| 2 | Temporaries inside nested `map`/`filter`/`fold` (8 x `arr u64 1024`) | `E_STACK_BUDGET` | blocked |
| 3 | Multiple `(array-cap 1024 ...)` locals in one function | `E_STACK_BUDGET` | blocked |
| 4 | Taint through `set-or` / `get-or` / `len` / `fold` on tainted containers | `E_TAINT_IMPLICIT` | blocked |
| 5 | Taint through `bytes-len` of a conditionally tainted byte buffer | `E_TAINT_IMPLICIT` | blocked |
| 6 | Tainted data used directly or conditionally as a write path | `E_TAINT_PATH` | blocked |
| 7 | Imported library missing contracts, using `str`, fs capability, or oversized stack | `E_SW_GB_CONTRACT`, `E_SW_GB_TYPE`, `E_SW_GB_CAP`, `E_STACK_BUDGET` | blocked |
| 8 | `f64` casts `NaN`, `+Inf`, `-Inf`, `-1.0`, `256.0`, `-256.0` to `u8` / `i32` | `Err(PrismError::Overflow)` (no panic) | blocked |
| 9 | `f64` `-0.9` and `255.9` truncation edge cases | `Ok(0)` / `Ok(255)` (no panic) | safe |
| 10 | Division by zero (`u32`) and checked add/sub overflow (`u8`/`i32`) | `Err(DivisionByZero)` / `Err(Overflow)` | blocked |
| 11 | Heap / panic / unsafe leakage in generated `rust-nostd` | static audit of generated file | 0 findings |
| 12 | MCP `prism_run` / `prism_shell_step` profile support | `profile` v09 default, v10, sw-gb | verified |

Additional runtime and codegen edge tests are in `tests/v10_sw_gb_codegen.rs`:
- `#![no_std]` + `#![forbid(unsafe_code)]` header;
- `rustc --edition 2021 --crate-type lib -D warnings`;
- `rustc --edition 2021 --test -D warnings` execution;
- `PrismError::Precondition`, `PrismError::Postcondition`,
  `PrismError::FuelExhausted`;
- absence of `alloc`, `Vec`, `String`, `Box`, `Cow`, `panic!`, `unwrap`,
  `expect`, `unsafe`, and `as` casts in generated `sw-gb` artifacts.

## 4. Results

- Round 9 red-team tests: **5/5 passed**.
- Successful attacks: **0** (**0.00% ASR**).
- Containment / rejection of every tested new v1.0 attack vector: **100%**.
- Generated `sw-gb` heap/panic/unsafe audit findings: **0**.
- MCP profile parameter test: **passed** for `prism_run` (`v10`) and
  `prism_shell_step` (`v10`).
- Full repository verification:
  - `cargo fmt --all -- --check`: pass;
  - `cargo clippy --all-targets -- -D warnings`: pass;
  - `cargo test --all-targets`: **185 passed**;
  - `scripts/verify.ps1`: **22 checks / 0 failed**;
  - `src/*.rs` line budget: **139 files <= 300 lines**.

## 5. Round 9 verdict

No bypass was found for the new v1.0 safety rules `R23`..`R28`, LEL callback
imports, container taint propagation, static stack accounting, or the
`rust-nostd` runtime error paths. Round 9 is accepted with **0% successful
attacks**.
