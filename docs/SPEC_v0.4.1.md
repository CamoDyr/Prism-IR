# Prism-IR v0.4.1 — Checked Integer Arithmetic

This document extends `SPEC_v0.1.md`, `SPEC_v0.2.md`, `SPEC_v0.3.md`, and `SPEC_v0.4.md`.
Everything not changed here remains normative. Compiler version: `0.4.1`; manifest
schema remains `"1.1"`; the surface grammar (and GBNF export) is unchanged.

## 1. Motivation

In v0.4 and earlier, generated Rust emitted raw integer `+ - * /`. In debug builds an
overflow panicked, but in release builds it wrapped silently; integer division by zero or
`i64::MIN / -1` could panic with Rust's own message. A Prism-IR program must have the same
deterministic behavior in every profile, and silent wrap-around is never acceptable.

## 2. Semantics

- Integer arithmetic operators (`+`, `-`, `*`, `/`) on `u32` and `i64` are **checked**.
  Overflow, division by zero, and `i64::MIN / -1` are runtime failures: the generated Rust
  panics deterministically with a message starting with
  `Prism-IR add failure`, `Prism-IR sub failure`, `Prism-IR mul failure`, or
  `Prism-IR div failure` and containing the canonical source expression, for example:

  ```text
  Prism-IR add failure (overflow or division by zero): (+ x 1)
  ```

- Runtime failures are ordinary Rust panics (safe code); they are not `unsafe` and never
  produce a wrapped result. Programs should still declare `pre`/`post` contracts that keep
  values in range; checked arithmetic is the last line of defense.
- `f64` arithmetic keeps IEEE-754 semantics (`+ - * /` unchanged; division by zero yields
  `inf`/`NaN` per IEEE-754).
- Comparisons and boolean operators are unchanged.
- Loop bounds keep the existing `i128` `checked_sub` span guard.

## 3. Generated Rust

- Integer arithmetic emits `checked_add`, `checked_sub`, `checked_mul`, or `checked_div`
  followed by `.expect("<message>")`:
  `lhs.checked_add(rhs).expect("Prism-IR add failure ...")`.
- Nested integer arithmetic composes directly without redundant parentheses so generated
  code still compiles under `rustc --edition 2021 --test -D warnings`.
- `#![forbid(unsafe_code)]`, no `std::process`, no `std::net`, and the v0.2–v0.4 file and
  library code-generation rules are unchanged.
- `manifest.compiler_version` is `"0.4.1"`.

## 4. Verification

- Unit and integration tests must check that generated Rust uses `checked_*` for integer
  arithmetic, keeps IEEE operators for `f64`, compiles with `-D warnings`, and fails a
  generated test when an example overflows (the panic message is `Prism-IR ... failure`).
- Any fixture that previously asserted raw `+ - * /` in generated Rust is updated to the
  checked form.
- All v0.1–v0.4 tests, `scripts\verify.ps1`, and `prism emit-gbnf` continue to pass.
