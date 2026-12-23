# Prism-IR v0.4 — Library Embedding Layer (LEL) Specification

This document extends `SPEC_v0.1.md`, `SPEC_v0.2.md`, and `SPEC_v0.3.md`. Everything not
changed here remains normative. Compiler version: `0.4.0`; manifest schema: `1.1`.

## 1. Goals and Constraints

- Keep `std` only, no external dependencies, no `unsafe`, no network, no process execution.
- Embed reusable Prism-IR libraries into a single safe Rust output file as isolated modules.
- Make cross-module call graphs acyclic and make capability/loop-purity rules hold across
  library boundaries.
- Provide a token-efficient `prism catalog` command for injecting available signatures into
  LLM prompts.
- Block library path traversal (`..`) and symlinks resolving outside `--lib-dir`.

## 2. Top-Level Forms

A module is a sequence of top-level forms in any order:

```lisp
(lib <name> (export fn1 fn2 ...))
(use "<lib>" (fn1) (fn2 as alias) ...)
(fn ...)
```

### 2.1 `(lib <name> (export ...))`

- Allowed at most once per module; a second declaration is `E_IMPORT`.
- `<name>` is an identifier `[A-Za-z_][A-Za-z0-9_]*` (not a reserved word).
- `(export ...)` lists one or more identifiers without duplicates.
- Every exported name must name a function defined in the same module, else `E_IMPORT`.
- A file loaded via `(use "<lib>" ...)` must contain exactly one `(lib <name> ...)` whose
  name equals the requested `<lib>`; missing/mismatched declaration is `E_IMPORT`.
- Functions defined but not exported are library-private helpers; they may be called by
  exported functions in the same library but cannot be imported.

### 2.2 `(use "<lib>" (fn [as alias]) ...)`

- Legal only at top level (not inside expressions).
- Requires at least one import item; an empty item list is `E_IMPORT`.
- Each item names a function that must be **exported** by `<lib>`; unknown or non-exported
  functions are `E_IMPORT`.
- The alias defaults to the function name. Aliases must be unique within the module and
  must not collide with local function names (`E_IMPORT`); reserved aliases are
  `E_RESERVED_IDENT`.
- Imported functions are called using their alias: `(call alias arg...)`.
- A module may import multiple libraries and may import the same library more than once
  provided item aliases remain unique.
- Libraries may themselves contain `(use ...)` forms; transitive imports are loaded
  recursively and deduplicated.

## 3. Resolution and Path Security

- Library files live in the directory passed by `--lib-dir <dir>` for `check`/`build`
  (and required for `catalog`).
- When `--lib-dir` is supplied, the compiler canonicalizes it (`fs::canonicalize`) and
  requires that it exists and is a directory; otherwise `E_LIB_IO`.
- Library names are restricted to simple identifiers. Any `..`, `/`, `\`, `:`, `.`, or
  other punctuation is rejected with `E_IMPORT` before touching the filesystem.
- The requested file is `<lib-dir>/<name>.prism`.
  - Missing/unreadable/non-UTF-8 files are `E_LIB_IO`.
  - After canonicalization, if the resolved file path does not start with the canonical
    `--lib-dir` path (e.g. an escaping symlink), the compiler emits `E_IMPORT`.
  - Symlinks resolving within `--lib-dir` are allowed.
- `(use ...)` without `--lib-dir` is `E_LIB_IO`.
- Compilation depth/library count is bounded by the dependency graph (cycles are rejected
  before unbounded recursion).

## 4. Acyclic Call Graphs

- Local function call cycles (direct, mutual, any length) remain `E_RECURSION` (v0.3).
- Library import cycles (`a -> b -> ... -> a`, including self-import) are rejected during
  loading with `E_CALL_CYCLE`; the diagnostic includes the cycle path.
- Since imports form a DAG after cycle rejection, cross-module function calls (always
  directed through imports) are acyclic; any cross-module cycle is reported as
  `E_CALL_CYCLE`.
- Calls in `pre`/`post` remain forbidden (`E_CALL_IN_CONTRACT`).

## 5. Capability Propagation Across Libraries

- Capability lattice remains `none < fs_read < fs_write`.
- The caller's declared capability must cover every callee's declared capability, whether
  the callee is local or imported (`E_CAP_DENIED`).
- A library function's signature carries its declared capability; importing it does not
  elevate or mask that capability.
- Capability rules apply identically inside libraries: a pure exported helper may not call
  an imported `fs_read`/`fs_write` function.

## 6. Loop Purity Across Library Boundaries

- `loop_bounded` step restrictions apply to local and imported callees:
  - no `(ret ...)` in step (`E_LOOP_BODY`);
  - no direct I/O in step (`E_CAP_DENIED`);
  - no calls to functions with `cap != none` (`E_CAP_DENIED`);
  - no nested `loop_bounded`, and no call to a function that transitively contains a
    `loop_bounded`, including imported library functions (`E_LOOP_BOUND`).
- Loop presence is propagated through the combined local/imported call graph before loop
  checks.
- Top-level calls to loop-bearing imported/local functions are allowed (sequential loops).

## 7. Code Generation

- The generated single `.rs` file keeps `#![forbid(unsafe_code)]` as the first line.
- Each imported library is emitted in its own module in alphabetical library-name order:

```rust
mod finance {
    pub fn tax_total(...) -> i64 { ... }
    #[cfg(test)]
    mod tests { use super::*; ... }
}
```

- Imported alias calls are rewritten to `crate::<lib>::<function>(args...)`; local calls
  remain `callee(args...)`.
- Library examples become tests inside that module's `#[cfg(test)] mod tests`, so all
  library and main examples run under `rustc --edition 2021 --test -D warnings`.
- Filesystem helpers are emitted once at crate root if any module (main or library) uses
  filesystem expressions; modules call them via `crate::prism_*`.
- No `unsafe`, `std::process`, or `std::net` is emitted; pure modules emit no `std::fs`.

## 8. Catalog: `prism catalog --lib-dir <dir> [--compact]`

- Canonicalizes `--lib-dir`, scans direct `*.prism` files (sorted), parses each with the
  normal lexer/parser, requires a valid `(lib ...)` declaration, and validates exports.
  Escaping symlinks and duplicate library names are rejected (`E_IMPORT`/`E_LIB_IO`).
- Output is deterministic, sorted by library name then function name (exports only):
  - default:
    ```text
    [math]
      fn clamp_i64(x: i64, lo: i64, hi: i64) -> i64 | cap none | pre 1 post 1 examples 3
    ```
  - `--compact` (token-efficient prompt format), one line per library:
    ```text
    math: clamp_i64(i64,i64,i64)->i64[none], max_i64(i64,i64)->i64[none], ...
    ```
- Errors are emitted as standard error JSON with exit code 1; usage errors exit 2.

## 9. Manifest Schema 1.1

`<out.rs>.manifest.json` fields:

- `schema_version`: `"1.1"`
- `compiler_version`: `"0.4.0"`
- `source_sha256`: SHA-256 of the main source file
- `rust_sha256`: SHA-256 of the full generated Rust file
- `libraries`: array sorted by library name:
  `{"name":"<lib>","file":"<lib>.prism","sha256":"<source SHA-256>"}`
- `functions`: main module function metadata as in v0.3
- `test_count`: total examples across main and all loaded libraries

All hashes use the in-crate `src/sha256.rs` implementation. No external dependencies.

## 10. Error Codes Added in v0.4

- `E_IMPORT`: malformed/duplicate/unknown library import, alias conflict, unexported
  function, invalid library name/path traversal, escaping symlink, missing/mismatched
  `(lib ...)` declaration.
- `E_LIB_IO`: missing/unreadable library directory/file, invalid UTF-8, `--lib-dir`
  required or not a directory.
- `E_CALL_CYCLE`: cross-module library/import call cycle (path included in message).
- Existing `E_CAP_DENIED`, `E_LOOP_BOUND`, `E_UNKNOWN_FN`, `E_CALL_ARITY`, etc. apply to
  imported calls as well.

## 11. CLI

```text
prism check <file.prism> [--lib-dir <dir>]
prism build <file.prism> -o <out.rs> [--lib-dir <dir>]
prism catalog --lib-dir <dir> [--compact]
prism emit-gbnf
```

Flags may appear in any order; duplicate/missing options or unknown arguments are
`E_USAGE` exit 2. `check`/`build` source/compile/library errors exit 1; output write
errors exit 2; success exit 0.

## 12. Built-in `stdlib/`

- `stdlib/math.prism` — `clamp_i64`, `min_i64`, `max_i64`, `abs_i64`, `ratio_scale`,
  `percent_i64` (safe clamp/min/max/integer ratios, clamped percent).
- `stdlib/finance.prism` — `safe_rate_bps`, `bps_of`, `add_bps`, `round_div`, `round_bps`,
  `tax_total` (basis-point, tax, half-up integer rounding; imports `math`).
- `stdlib/visual.prism` — `progress_pct`, `bar_units`, `bar_fill`, `bar_level`,
  `status_label`, `bar_pattern`, `report_write` (ASCII progress bars/status and sandbox
  report writing with `cap fs_write`).

All stdlib functions carry contracts and examples and are validated in `scripts/verify.ps1`.
