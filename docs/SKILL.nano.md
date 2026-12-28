# Prism-IR v0.4.1 - Quick Reference (LEL libraries)
Prism-IR is an S-expression language compiled to safe Rust (`#![forbid(unsafe_code)]`).

## Top-level forms
```lisp
(lib name (export fn1 fn2 ...))        ; library declaration (one per module)
(use "name" (fn1 as alias) (fn2))      ; import exported functions (needs --lib-dir)
(fn name ((p type) ...) -> type ...)   ; function definition
```
- Types: `u32`, `i64`, `f64`, `bool`, `str`.
- Clauses before body: one `(cap none|fs_read|fs_write)`, >=1 `pre`, `post`, `example`.
- Capabilities: `none < fs_read < fs_write`; caller cap >= callee cap (`E_CAP_DENIED`).
- Calls: local or imported alias, `(call f arg...)`; cycles local `E_RECURSION`,
  cross-module `E_CALL_CYCLE`; calls/loops forbidden in `pre`/`post`.

## Expressions
- Literals, identifiers, `(let ((x T e) ...) body)`, `(if c t e)`, `(ret e)`.
- Arithmetic `+ - * /`; compare `== != < <= > >=`; `(and a b)`, `(or a b)` (binary), `(not a)`; `(to-f64 e)`.
- Integer `+ - * /` are checked (overflow/div-by-zero panic `Prism-IR ... failure`); `f64` stays IEEE.
- Filesystem under `./sandbox`: `(read-file p)`, `(file-exists p)`, `(write-file p c)`, `(append-file p c)`.
- Bounded loops:
  `(loop_bounded ((i u32|i64) start end) ((acc T) init) (max_steps N) step)`
  - `N` literal `1..=100000`; index/acc types match; `i,acc` scoped in `step`.
  - `step` pure: no `ret` (`E_LOOP_BODY`), no I/O/cap calls (`E_CAP_DENIED`), no nested or
    loop-bearing callees including imported libraries (`E_LOOP_BOUND`).
  - Sequential loops/top-level calls allowed; runtime `checked_sub` guard + `Loop bound exceeded`.
- Sandbox paths relative `/` only, no `..`, `.`, prefix, backslash; symlink escapes rejected.
- Reserved: `_`, `result`, `unsafe`, Rust keywords, `__prism_*` (`E_RESERVED_IDENT`).

## LEL libraries (v0.4)
- `(use "math" (clamp_i64 as clamp))` resolves `<lib-dir>/math.prism`.
- Library file must declare `(lib math (export clamp_i64 ...))`; only exported functions importable.
- `--lib-dir` is canonicalized; bad `..`/paths -> `E_IMPORT`; missing/unreadable -> `E_LIB_IO`;
  symlinks resolving outside `--lib-dir` -> `E_IMPORT`.
- Imported alias maps to `crate::<lib>::<fn>`; each library becomes isolated `mod <lib> { ... }`.
- Import/call cycles -> `E_CALL_CYCLE`; caps and loop purity checked across boundaries.
- Built-in `stdlib/`: `math` (clamp/min/max/abs/ratio/percent), `finance` (bps/tax/rounding),
  `visual` (progress/bar/status/report_write).

## Typing and examples
- Integer literals adopt expected `u32`/`i64`/`f64`, else default `i64`; float literals `f64`.
- Ranges: `u32` 0..=4294967295; `i64` min..=max; mismatch `E_LITERAL` / `E_TYPE`.
- Examples list params in declaration order; each function emits `test_<fn>_examples`.

## CLI
```text
prism check <file.prism> [--lib-dir <dir>]
prism build <file.prism> -o <out.rs> [--lib-dir <dir>]
prism catalog --lib-dir <dir> [--compact]
prism emit-gbnf
```
- `catalog` prints function signatures for prompts; `--compact` uses one line per library:
  `math: clamp_i64(i64,i64,i64)->i64[none], ...`.
- Exit codes: 0 ok, 1 source/compile/lib error, 2 usage/output error.
- Errors: `{"status":"error","errors":[{"code","node","line","col","message","hint"}]}` sorted by `(line,col,code)`.
- Manifest `schema_version "1.1"`, compiler `0.4.1`, `libraries` with SHA-256; generated Rust safe.
