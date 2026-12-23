# Prism-IR v0.1 — Implementation Plan

Status: accepted plan (Stage 1). Normative source remains `docs\SPEC_v0.1.md`.
Note: subagent delegation was unavailable in this session (the runtime rejected every
subagent call while attaching a missing memory file), so this plan was produced directly
and the final report records `Subagent: not available`.

## 1. Architecture and module boundaries

All sources live in `src\` and stay at or below 300 lines including inline unit tests.

| Module | Est. lines | Responsibility |
|---|---|---|
| `src\lexer.rs` | ~260 | UTF-8 scanning, line/col tracking, tokens, string escapes, numbers, atoms, lexical diagnostics (`E_LEX`, `E_IDENT`), canonical token text. |
| `src\ast.rs` | ~180 | `Type`, `BinOp`, `Literal`, `Expr`, `Func`, `Module`; literal validation/rendering; Rust and Prism string escaping. |
| `src\parser.rs` | ~290 | Depth/balance pre-scan (`E_DEPTH`, `E_PAREN`), top-level splitting, function/clause/example/expression grammar, structural diagnostics. |
| `src\diagnostics.rs` | ~140 | `Diagnostic`, sorting by `(line, col, code)`, hand-written JSON escaping and response builders. |
| `src\types.rs` | ~295 | Scopes, bidirectional typing, literal adoption/ranges, reserved/duplicate bindings, contracts, examples, `Never`. |
| `src\security.rs` | ~90 | Capability clause count and whitelist audit (`E_CAP_*`). |
| `src\sha256.rs` | ~125 | Dependency-free SHA-256 and lowercase hex encoding. |
| `src\codegen_rust.rs` | ~220 | Deterministic safe Rust generation, IIFE body + contracts, `#[cfg(test)]` example tests. |
| `src\gbnf.rs` | ~95 | Static GBNF grammar export (>= 500 chars, all forms/types/operators). |
| `src\lib.rs` | ~140 | Public compile pipeline, manifest JSON, re-exports. |
| `src\main.rs` | ~170 | CLI parsing (`check`, `build`, `emit-gbnf`), exit codes 0/1/2, atomic writes. |

Integration tests live in `tests\compiler.rs` (no line budget) and cover CLI, generated Rust,
manifest, JSON diagnostics, GBNF, every expression form and every error family. Small inline
unit tests sit in `ast.rs`, `diagnostics.rs`, `lexer.rs`, `sha256.rs`, `security.rs`, `types.rs`,
`codegen_rust.rs`, `gbnf.rs` to satisfy module-level test coverage.

## 2. Tricky semantics resolved

1. **Negative numbers vs minus.** The lexer classifies an atom as `NUMBER` only when it matches
   `-?[0-9]+(\.[0-9]+)?` exactly. `-` alone is the binary minus operator. `-5` is a number;
   `--5`, `1.2.3`, `12x` are `E_LEX`/`E_IDENT` as appropriate (`E_LEX` for malformed number,
   `E_IDENT` for atoms that are neither keyword/operator/identifier).
2. **Line/column.** 1-based char columns; `\r\n`, `\n`, `\r` each end one line. Tabs count as
   one column. Diagnostics point to the first character of the offending token or opening paren.
3. **Canonical node.** A token error uses the token's canonical text. A form error uses the
   canonical text of the form's tokens joined with single spaces, without the outer parentheses
   (matching `node: "cap fs_read"` in SPEC section 2), truncated to 120 chars with `...`.
   Expression canonical text for assert messages includes parentheses and single spaces
   (`(> total 0)` for `total > 0`; `(and (>= result 0.0) (<= result 100.0))`).
4. **Depth and balance.** After lexing, a pre-scan counts tokens: depth > 128 yields `E_DEPTH` at
   the opening paren that crosses the limit; unmatched `)` yields `E_PAREN` at that token;
   unclosed `(` yields `E_PAREN` at the innermost unclosed opening paren.
5. **Error collection and sorting.** Lexer and parser collect diagnostics; type checking
   collects diagnostics per function and continues where recovery is safe; all diagnostics are
   sorted by `(line, col, code)` before JSON emission. Error recovery returns the expected type
   when available to suppress cascade errors.
6. **Bidirectional integer literals.** Function body, `(ret e)`, `let` initializer, arithmetic
   operator with numeric expected type, arithmetic/ordering literal adoption, and equality
   literal adoption provide expected types. Unconstrained integer literals default to `i64`.
   Range checks: `u32` `0..=4294967295`, `i64` `-9223372036854775808..=9223372036854775807`,
   converted `f64` must be finite. Float literals are always `f64`; non-`f64` expectation is
   `E_LITERAL`. Boolean/string mismatches are `E_TYPE`.
7. **Contract typing.** `pre`/`post` are checked unconstrained, then required to be `bool`;
   failure is `E_CONTRACT_TYPE`, suppressed if an inner error already fired.
8. **`Never` and early return.** `(ret e)` checks `e` against the function return type and has
   type `Never`. `if` unifies `Never` with any type; two `Never` give `Never`. The body accepts
   the return type or `Never`. Top-level `(ret e)` is naturally equivalent to body `e`.
9. **Postconditions on early `ret`.** Every function body is emitted as
   `let result: T = (|| -> T { <body> })();` followed by postcondition asserts and `result`.
   `(ret e)` inside generated code emits `return <e>;` (inside a block when used in expression
   position), so early returns leave the closure before postconditions run on `result`.
10. **Clause order and duplicates.** Any number of `pre`/`post`/`example` clauses may precede
    the body in any order; a clause after the body or a second body expression is `E_SYNTAX`.
    More than one `cap` is `E_CAP_DUPLICATE`; missing clauses yield the specific `E_*_MISSING`.
11. **Identifiers.** Lexer emits identifiers matching `[A-Za-z_][A-Za-z0-9_]*`; keywords/types
    are keyword tokens and cannot be identifiers. Reserved names (`result`, `unsafe`, Rust
    keywords) are rejected with `E_RESERVED_IDENT` at definitions and unbound references;
    `result` is bound only in `post` scope. Parameters and all `let` names in a function share
    one duplicate namespace (`E_DUPLICATE_BINDING`).
12. **Examples.** Arguments must list every parameter once in declaration order (`E_EXAMPLE`).
    Each literal is validated against its parameter type and the expected literal against the
    return type, allowing integer literals for `f64`; any mismatch/range error is `E_EXAMPLE`.
    Rendering normalizes numbers via validated parsing (`i128` integers, `{:?}` floats).
13. **Generated Rust formatting.** First line `#![forbid(unsafe_code)]`; LF newlines; 4-space
    indent; functions in source order; deterministic; Rust string escaping for literals and
    assert messages; no `unsafe`, process, net, or fs constructs.
14. **Atomic build.** Compilation, Rust generation, manifest generation, and hashing happen in
    memory. Files are written only after success; on any error existing output and manifest are
    untouched. Manifest keys are emitted in the SPEC order; hashes cover raw source bytes and
    generated UTF-8 Rust bytes.

## 3. Requirement trace

| ID | Requirement (source) | Implementation | Verification |
|---|---|---|---|
| R1 | Lexical rules, tokens, escapes, comments, line endings (SPEC 3) | `lexer.rs` | unit tests, valid/invalid fixtures |
| R2 | Grammar: module/fn/params/clauses/expressions (SPEC 4) | `parser.rs`, `ast.rs` | integration tests, fixtures |
| R3 | Structural rules: no fns, duplicate fn, clause order, missing clauses (SPEC 4) | `parser.rs`, `security.rs` | integration tests, fixtures |
| R4 | Depth 128 and paren errors (SPEC 4) | `parser.rs` pre-scan | depth fixture, unit test |
| R5 | Identifiers, reserved list, duplicate bindings (SPEC 5) | `lexer.rs`, `parser.rs`, `types.rs` | fixtures, unit/integration tests |
| R6 | Scopes and unbound identifiers (SPEC 6) | `types.rs` | unbound fixture, tests |
| R7 | Bidirectional typing, literal adoption/ranges, Float rules (SPEC 6) | `types.rs`, `ast.rs` | integration tests |
| R8 | Operators: arithmetic, ordering, equality, boolean, `to-f64` (SPEC 6) | `types.rs`, `codegen_rust.rs` | integration tests |
| R9 | `if` unification, `Never`, `ret`, top-level `(ret e)` (SPEC 6) | `types.rs`, `codegen_rust.rs` | `if_ret` fixture, tests |
| R10 | Contract typing `E_CONTRACT_TYPE` (SPEC 6) | `types.rs` | integration test |
| R11 | Examples syntax/order/literals/tests/manifest test_count (SPEC 7) | `parser.rs`, `types.rs`, `codegen_rust.rs`, `lib.rs` | fixtures, tests, smoke Rust |
| R12 | Capabilities: none/fs_read/fs_write/unknown/duplicate/missing (SPEC 8) | `security.rs` | fixtures, tests |
| R13 | Generated Rust header, contracts, early ret, strings, compile+tests (SPEC 9) | `codegen_rust.rs` | smoke build, `rustc --test` |
| R14 | CLI check/build/emit-gbnf, JSON-only stdout, exit codes 0/1/2 (SPEC 2) | `main.rs` | integration tests, verify.ps1 |
| R15 | Error object shape, sorting, JSON escaping, hints (SPEC 2, 13) | `diagnostics.rs` | unit/integration tests, fixtures |
| R16 | Build manifest keys, SHA-256 vectors, hashes match files (SPEC 10) | `sha256.rs`, `lib.rs`, `main.rs` | vector tests, smoke manifest check |
| R17 | GBNF export >=500 chars with all tokens (SPEC 11) | `gbnf.rs` | CLI test, verify.ps1 |
| R18 | Zero dependencies, edition 2021, std only (SPEC 1) | `Cargo.toml` | `cargo metadata` check |
| R19 | Files <= 300 lines (AGENTS 3, Done 3) | all `src\*.rs` | verify.ps1 line limit |
| R20 | Docs: SKILL.nano <=60 lines, SKILL.standard 100..170, README (Done 8) | `docs\SKILL.*.md`, `README.md` | verify.ps1 documentation |
| R21 | Training kit files, schema, reward, QLoRA script, sync script, runbook (SPEC 12; internal kit, not in public snapshot) | `training\*` | py_compile, PowerShell parser, verify.ps1 |
| R22 | Contract: deterministic, complete, no placeholders/unsafe (PROMPT constraints) | all sources | clippy, audit, code review |
| R23 | Verification harness cold run exits 0 with per-check status (Done 10) | `scripts\verify.ps1` | cold run |
| R24 | >= 24 passing tests, fmt clean, clippy zero warnings (Done 1) | unit + `tests\compiler.rs` | cargo fmt/clippy/test |

Done criteria mapping: 1→R24; 2→R18; 3→R19; 4/5→R13/R16; 6→R11/R12/R15; 7→R17; 8→R20;
9→R21; 10→R23; 11→this document and final report.

## 4. Change list

- C-01 `Cargo.toml` — package `prism` 0.1.0, edition 2021, empty dependencies.
- C-02 `src\sha256.rs` — SHA-256 implementation and NIST vector tests.
- C-03 `src\diagnostics.rs` — diagnostic type, sorting, JSON escape/builders + tests.
- C-04 `src\ast.rs` — AST, types, literal validation/rendering, escaping + tests.
- C-05 `src\lexer.rs` — lexer and its unit tests.
- C-06 `src\parser.rs` — depth/balance checks, parser, canonical nodes + tests.
- C-07 `src\types.rs` — static semantics and checks + tests.
- C-08 `src\security.rs` — capability audit + tests.
- C-09 `src\codegen_rust.rs` — deterministic safe Rust emitter + tests.
- C-10 `src\gbnf.rs` — GBNF grammar export + tests.
- C-11 `src\lib.rs` — public pipeline, manifest JSON, smoke compilation helper.
- C-12 `src\main.rs` — CLI, exits, atomic writes.
- C-13 `tests\compiler.rs` — integration suite (forms, errors, CLI, manifest, GBNF).
- C-14 `examples\`/`fixtures\` — verify coverage of >= 12 invalid categories (extend if needed).
- C-15 `scripts\verify.ps1` — keep fenced harness baseline, extend if a Done criterion needs it.
- C-16 `docs\SKILL.nano.md`, `docs\SKILL.standard.md`, `README.md` — progressive docs.
- C-17 (internal only; not in public snapshot) `training\README.md`, `dataset_format.md`,
  `generate_dataset.py`, `reward_grpo.py`, `train_qlora.py`, `requirements.txt`,
  `sync_dataset.ps1` — remote-training handoff kit.
- C-18 `tasks.md` — mark checks complete only after observed PASS evidence.

## 5. Resolved objections

1. **IIFE vs direct body assignment.** Objection: wrapping every body in a closure may look
   heavier than the sample in PROMPT. Resolution: SPEC section 9 explicitly recommends the
   IIFE pattern to guarantee postconditions on early `ret` inside nested `if`; the output is
   deterministic and the sample shape is preserved semantically (asserts, `result`, tests).
2. **Fail-fast vs multi-error parsing.** Objection: top-level recovery could corrupt columns.
   Resolution: lexical, depth, and balance errors return the whole token-level diagnostic list;
   balanced top-level forms are parsed independently so one bad function does not hide another;
   missing-clause checks run per parsed function; all diagnostics are sorted deterministically.
3. **`E_LITERAL` vs `E_TYPE`.** Objection: ambiguity when a literal meets a non-numeric type.
   Resolution: literal-specific errors follow SPEC 6 literally (`E_LITERAL` for integer/float
   literal incompatible with its expected type or out of range; `E_TYPE` for boolean/string
   literal mismatch); operator operand mismatches emit `E_TYPE`; contract non-bool emits
   `E_CONTRACT_TYPE`; example literal problems emit `E_EXAMPLE`.
4. **Closure of `result` scope.** Objection: `result` is reserved yet needed in `post`.
   Resolution: `result` is never a valid declaration name; it is injected into `post` scope
   only, with the function return type; in all other scopes it produces `E_RESERVED_IDENT`.
5. **`build` atomicity.** Objection: writing output before manifest can leave partial artifacts.
   Resolution: source read, compile, codegen, hash, and manifest serialization all finish in
   memory; writes happen at the end; I/O write failures exit 2 without partial success claims.

## 6. Test inventory (>= 24 total)

- Unit: SHA-256 empty/abc vectors (2); JSON escaping + sorting (2); literal validation/render
  (2); AST string escaping (1); lexer negative number/escape/ident error (3); parser depth /
  unknown form (2); types `Never`/literal adoption (2); security cap codes (2); codegen header/
  IIFE/tests (2); GBNF tokens (1).
- Integration (`tests\compiler.rs`): accuracy compile + generated tests executed via rustc
  (2), every expression form (arithmetic, ordering, equality, boolean, not, to-f64, let, if,
  ret) (3), strings/escapes (1), examples/test_count (1), manifest fields (1), reserved/dup
  binding/unbound (2), contract type/example mismatch/cap errors (3), depth/paren/syntax (2),
  CLI check ok/error JSON and build atomicity + exit 2 usage (3), GBNF output (1), SHA manifest
  roundtrip (1), multi-function/module errors sorted (1).

## 7. CLI pipeline order

`main.rs`: parse argv -> usage errors exit 2 JSON (`E_USAGE`) -> for `check`/`build` read file
(I/O read error exit 1 `E_IO`) -> lex -> depth/balance pre-scan -> parse -> capability audit ->
type/example checks -> sort diagnostics; if any -> print error JSON, exit 1 (no writes) ->
codegen Rust string -> for `build` compute SHA-256 of source bytes and Rust bytes, build
manifest JSON -> write output then manifest (write failure exit 2 `E_IO`) -> print single JSON
line -> exit 0. `emit-gbnf` prints grammar to stdout exit 0; extra args exit 2.
