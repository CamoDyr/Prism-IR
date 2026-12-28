# Prism-IR v0.4.1 - Standard Guide (LEL libraries)

Prism-IR is a deterministic S-expression intermediate language compiled to safe Rust
(`#![forbid(unsafe_code)]`). The compiler validates contracts, emits Rust tests from
`example` clauses, supports bounded loops and intra-module calls, and adds the Library
Embedding Layer (LEL): explicit `(lib ...)`/`(use ...)` imports resolved from `--lib-dir`.
Normative contracts: `docs\SPEC_v0.1.md` through `docs\SPEC_v0.4.1.md`; this is the working guide.

## 1. Module Structure

A module contains one or more top-level forms in any order: one optional
`(lib <name> (export fn1 fn2 ...))`, zero or more `(use "<lib>" (fn [as alias]) ...)`,
and `(fn ...)` definitions. A library file intended for import must declare `(lib ...)`
with the same name as its filename stem (`math.prism` -> `(lib math ...)`). Exported
functions must exist in the module; only exported functions are importable. Duplicate
`(lib ...)`, missing functions, malformed forms, or empty modules fail with `E_SYNTAX`,
`E_IMPORT`, or `E_NO_FUNCTIONS`.

```lisp
(use "finance" (tax_total) (round_bps as round_alias))
(fn total ((amount i64) (rate i64)) -> i64
  (cap none)
  (pre (and (>= amount 0) (and (>= rate 0) (<= rate 10000))))
  (post (>= result amount))
  (example (amount 1000) (rate 825) => 1082)
  (call tax_total amount rate))
```

Each function has a unique name, zero or more `(name type)` parameters, a return type,
exactly one `(cap none|fs_read|fs_write)`, at least one `pre`, `post`, and `example`
clause before its single body expression. Missing/duplicate clauses report
`E_CAP_MISSING`, `E_CAP_DUPLICATE`, `E_PRE_MISSING`, `E_POST_MISSING`, or
`E_EXAMPLE_MISSING`. Duplicate function names report `E_DUPLICATE_FN`.

## 2. Lexical Rules

- UTF-8 source; `;` starts a comment; parentheses delimit S-expressions.
- Numbers match `-?[0-9]+(\.[0-9]+)?`; a leading `-` belongs to a number only if a digit
  follows; lone `-` is subtraction.
- Strings use double quotes with escapes `\\`, `\"`, `\n`, `\t`, `\r`; other escapes,
  raw newlines, or unterminated strings are `E_LEX`.
- Keywords/operators: `fn let if ret pre post example cap and or not true false`,
  `u32 i64 f64 bool str to-f64 read-file write-file append-file file-exists`, `call`,
  `loop_bounded`, `max_steps`, `lib export use as`, and `+ - * / == != < <= > >= -> =>`.
- Reserved identifiers: `_`, `result`, `unsafe`, `__prism_*`, and Rust keywords
  (`as async await break const continue crate dyn else enum extern for impl in loop
  match mod move mut pub ref return self Self static struct super trait type use where
  while`, plus `abstract become box do final macro override priv try typeof unsized
  virtual yield`). Parameters, let bindings, and loop variables share one per-function
  namespace; reuse is `E_DUPLICATE_BINDING`.

## 3. LEL Imports and Paths

- `(use "<lib>" (fn1 as alias) (fn2))`: library names are simple identifiers
  `[A-Za-z_][A-Za-z0-9_]*`; separators, `..`, dots, or punctuation are `E_IMPORT`.
- With `--lib-dir <dir>`, the directory is canonicalized (`fs::canonicalize`) and must
  exist and be a directory (`E_LIB_IO`). `<lib>.prism` is resolved under it; missing
  files or read/UTF-8 errors are `E_LIB_IO`; a resolved path outside the canonical
  `--lib-dir` (for example an escaping symlink) is `E_IMPORT`.
- `(use ...)` without `--lib-dir` is `E_LIB_IO`. Each imported item must name a function
  defined and listed in the target `(lib ... (export ...))`, otherwise `E_IMPORT`.
  Aliases must be unique and must not collide with local function names (`E_IMPORT`);
  reserved aliases are `E_RESERVED_IDENT`.
- Import cycles, including self-import or a path through several libraries, are
  `E_CALL_CYCLE`. Cross-module calls are checked using resolved signatures: caller
  capability must cover callee capability (`E_CAP_DENIED`), and loop steps cannot call
  imported functions with capability or loop-bearing bodies (`E_CAP_DENIED`/`E_LOOP_BOUND`).

## 4. Types and Expressions
Types are `u32`, `i64`, `f64`, `bool`, `str` (Rust `&'static str`).

| Form | Meaning |
|---|---|
| literal / identifier | number, string, `true`, `false`, or bound name |
| `(let ((x T e) ...) body)` | sequential immutable bindings |
| `(if c t e)` | `c: bool`; branches unify (`ret` is `Never`) |
| `(ret e)` | return from function, then postconditions run |
| `(+ a b)`, `(- a b)`, `(* a b)`, `(/ a b)` | numeric arithmetic (`/` truncates ints) |
| `(== a b)`, `(!= a b)`, `(< a b)`, `(<= a b)`, `(> a b)`, `(>= a b)` | equality/order |
| `(and a b)`, `(or a b)`, `(not a)` | binary bool operators and negation |
| `(to-f64 e)` | convert `u32`, `i64`, or `f64` to `f64` |
| `(read-file p)` / `(file-exists p)` | sandbox read/exists (`fs_read`/`fs_write`) |
| `(write-file p c)` / `(append-file p c)` | sandbox write/append returning `bool` (`fs_write`) |
| `(call fn arg...)` | local or imported alias call; zero args `(call fn)` |
| `(loop_bounded ...)` | bounded accumulator loop (section 5) |

`(let () body)` equals `body`. Unknown identifiers are `E_UNBOUND`; unknown forms
`E_UNKNOWN_FORM`. Literal typing: integers adopt expected `u32`/`i64`/`f64`, else `i64`;
floats are `f64`; ranges `u32 0..=4294967295`, `i64 min..=max`; invalid literal use is
`E_LITERAL`, other mismatches `E_TYPE`. Arithmetic/ordering require matching numeric
types; equality requires matching types; `and`/`or`/`not` require `bool`. Filesystem paths
are relative `/`-separated without `.`, `..`, prefixes, or backslashes; runtime stores
under `./sandbox`, rejects symlink paths/escapes without panicking (`false` or `""`).

## 5. Calls, Capabilities, and Bounded Loops

- Calls resolve against local functions plus imported aliases before bodies are checked,
  so forward calls work. Unknown callee `E_UNKNOWN_FN`, wrong arity `E_CALL_ARITY`,
  wrong argument type `E_TYPE`; calls in contracts are `E_CALL_IN_CONTRACT`.
- Local call cycles (direct/mutual/longer) are `E_RECURSION`; LEL import/call cycles are
  `E_CALL_CYCLE`. Capabilities form `none < fs_read < fs_write`; callers must cover
  callees (`E_CAP_DENIED`). Contracts always have `(cap none)`, must be `bool`, cannot
  contain `ret` (`E_CONTRACT_TYPE`) or calls/loops.
- `(loop_bounded ((i u32|i64) start end) ((acc T) init) (max_steps N) step)`:
  `N` literal `1..=100000` (`E_LOOP_BOUND`); index `u32`/`i64`; bounds/init/step types
  must match (`E_TYPE`); `i`,`acc` scoped only in `step`; duplicate bindings
  `E_DUPLICATE_BINDING`; loops/ret forbidden in contracts (`E_LOOP_IN_CONTRACT`).
- Loop `step` is pure: `ret` is `E_LOOP_BODY`; I/O and calls to non-`none` callees are
  `E_CAP_DENIED`; nested loops and calls to functions that transitively contain loops
  (including across libraries) are `E_LOOP_BOUND`. Sequential loops/top-level calls are
  allowed. Generated Rust computes `span = end - start` via `checked_sub` on `i128`,
  asserts `span <= N` with `Loop bound exceeded`, then runs `for i in start..end`.

## 6. Examples and Generated Rust
`(example (p1 lit1) ... => litResult)` lists every parameter once in declaration order;
missing/extra/reordered/wrong-type examples report `E_EXAMPLE`. Each function emits
`test_<name>_examples` (`f64` compares with `abs() < 1e-9`, others `assert_eq!`).

Output starts with `#![forbid(unsafe_code)]`, is deterministic, emits functions in source
order, asserts preconditions, evaluates the body in an immediately invoked closure binding
`result`, asserts postconditions, and returns `result`. Local calls emit `callee(args...)`;
imported alias calls emit `crate::<lib>::<name>(args...)`. Each imported library is emitted
as `mod <lib> { ... }` with its own `#[cfg(test)] mod tests`; outputs remain free of
`unsafe`, `std::process`, and `std::net`. Integer `+ - * /` emit `checked_*` + `.expect` (overflow/div-by-zero panic deterministically); `f64` is IEEE. Filesystem helpers (`std::fs`, `std::io`,
`std::path`, `Box::leak`) are injected once at crate root only when any module uses I/O;
library modules call them via `crate::prism_*`.

## 7. CLI, Catalog, Diagnostics, and Manifest

```text
prism check <file.prism> [--lib-dir <dir>]
prism build <file.prism> -o <out.rs> [--lib-dir <dir>]
prism catalog --lib-dir <dir> [--compact]
prism emit-gbnf
```

`check` prints `{"status":"ok","functions":N}` (exit 0) or error JSON (exit 1).
`build` writes `<out.rs>` and `<out.rs>.manifest.json` only on success (exit 0); usage
and output-write errors exit 2. `catalog` canonicalizes `--lib-dir`, scans `*.prism`,
requires each file to declare `(lib ...)`, and prints exported signatures sorted by
library and function name; default lines are
`  fn name(p: type, ...) -> ret | cap none | pre 1 post 1 examples 2`; `--compact` prints
one line per library: `math: clamp_i64(i64,i64,i64)->i64[none], ...`. `emit-gbnf` prints
static GBNF covering `lib`/`export`/`use`/`as`, `call`, and `loop_bounded`.

Error JSON: `{"status":"error","errors":[{"code","node","line","col","message","hint"}]}`,
sorted by `(line, col, code)`, all fields non-empty, positions 1-based, nodes truncated
to 120 chars. Codes: `E_LEX E_IDENT E_PAREN E_SYNTAX E_DEPTH E_UNKNOWN_FORM
E_NO_FUNCTIONS E_DUPLICATE_FN E_RESERVED_IDENT E_DUPLICATE_BINDING E_UNBOUND E_TYPE
E_LITERAL E_CONTRACT_TYPE E_CAP_MISSING E_CAP_DUPLICATE E_CAP_DENIED E_CAP_UNKNOWN
E_UNKNOWN_FN E_CALL_ARITY E_CALL_IN_CONTRACT E_RECURSION E_CALL_CYCLE E_LOOP_BOUND
E_LOOP_BODY E_LOOP_IN_CONTRACT E_IMPORT E_LIB_IO E_PRE_MISSING E_POST_MISSING
E_EXAMPLE_MISSING E_EXAMPLE E_IO E_USAGE E_INTERNAL`.

Manifest fields (schema `"1.1"`, compiler `"0.4.1"`): `source_sha256`, `rust_sha256`,
`libraries` (`name`, `file`, `sha256` for every loaded library, sorted by name),
`functions` (main module: name, params `"name:type"`, return_type, capability,
pre/post/example counts), and `test_count` (main + library examples). SHA-256 lives in
`src\sha256.rs` with zero dependencies.

Built-in `stdlib/`: `math.prism` (`clamp_i64`, `min_i64`, `max_i64`, `abs_i64`,
`ratio_scale`, `percent_i64`), `finance.prism` (`safe_rate_bps`, `bps_of`, `add_bps`,
`round_div`, `round_bps`, `tax_total`; imports `math`), `visual.prism` (`progress_pct`,
`bar_units`, `bar_fill`, `bar_level`, `status_label`, `bar_pattern`, `report_write`).
Use `prism catalog --lib-dir stdlib --compact` in LLM system prompts.

Run `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1` for the full suite:
formatting, clippy, tests, zero dependencies, 300-line limit, smoke build, safety,
v0.2/v0.3/v0.4 fixtures, LEL path/cycle/cap/loop diagnostics, catalog, manifest hashes,
GBNF, and docs budgets.
