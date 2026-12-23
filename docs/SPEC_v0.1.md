# Prism-IR v0.1 — Normative Specification (MVP)

Status: normative contract for the v0.1 MVP compiler (historical; the current compiler is v0.4).
This file outranks summaries and notes. Every requirement below is testable.

## 1. Scope and non-goals

v0.1 delivers a deterministic compiler from Prism-IR S-expression modules to safe Rust:

- lexer, parser, AST, type checker, capability audit, Rust code generator, JSON diagnostics,
  GBNF export, CLI, SHA-256 build manifest;
- zero external crate dependencies (Rust standard library only, edition 2021);
- one or more functions per module, pure value semantics, no loops, no mutation, no calls,
  no networking, no processes, no filesystem capabilities;
- in the original MVP scope, a remote-training handoff kit (documents and scripts) for a
  separate host; that internal kit is not included in this public repository.

Out of scope for v0.1: filesystem capabilities (`fs_read`, `fs_write`), loops, recursion,
function calls, generics, modules/imports, FFI, WASM/TS/Py backends, dataset generation runs,
model training runs, benchmarks, legal filings.

## 2. CLI contract

Binary name: `prism`. Package name `prism`, version `0.1.0`, edition 2021.

| Command | Success | Failure |
|---|---|---|
| `prism check <file.prism>` | exit 0, stdout `{"status":"ok","functions":N}` | exit 1, error JSON |
| `prism build <file.prism> -o <out.rs>` | exit 0, writes `<out.rs>` and `<out.rs>.manifest.json`, stdout `{"status":"ok","output":"<out.rs>","manifest":"<out.rs>.manifest.json","functions":N}` | exit 1, error JSON; existing output and manifest stay unchanged |
| `prism emit-gbnf` | exit 0, prints GBNF grammar to stdout | exit 2, error JSON |
| bad arguments / unknown command | — | exit 2, error JSON |

Rules:
- For `check` and `build`, stdout contains only one JSON object and nothing else.
- `build` requires `-o <path>`; the output path is created only after successful parsing,
  type checking, capability audit, and code generation.
- Paths in JSON are echoed exactly as passed on the command line.
- Diagnostic messages, hints, and code identifiers are in English.
- Exit codes: 0 success, 1 input program error (lex/parse/type/capability/contract/example/I/O
  while reading the source), 2 CLI usage error or I/O while writing output.

Error JSON shape (exit 1):

```json
{"status":"error","errors":[{"code":"E_CAP_UNSUPPORTED","node":"cap fs_read","line":2,"col":3,"message":"Capability 'fs_read' is recognized but not supported in v0.1","hint":"Use (cap none) in v0.1; filesystem capabilities arrive in v0.2."}]}
```

- `errors` is a non-empty array sorted by `(line, col, code)`.
- Every error object has exactly these keys: `code` (string, non-empty), `node` (string,
  non-empty), `line` (integer ≥ 1), `col` (integer ≥ 1), `message` (string, non-empty),
  `hint` (string, non-empty).
- `line` and `col` are 1-based and point to the first character of the offending token,
  opening parenthesis, or atom. For whole-form problems `node` is the canonical source text
  of the offending form with whitespace collapsed to single spaces and truncated to 120 chars.
- JSON strings are escaped by the compiler itself (`"`, `\`, control chars as `\n`, `\r`, `\t`,
  `\u00XX`); no external serialization crate is used.

## 3. Lexical structure

- Encoding: UTF-8. Line endings `\n`, `\r\n`, `\r` are accepted.
- Whitespace: space, tab, CR, LF separates tokens.
- Comments: `;` to end of line (ignored).
- Delimiters: `(` and `)`.
- Tokens:
  - `NUMBER`: `-?[0-9]+(\.[0-9]+)?` (optional leading `-` only when directly followed by a digit).
  - `STRING`: `"` ... `"` with escapes `\\`, `\"`, `\n`, `\t`, `\r`; any other escape or a
    newline/EOF before the closing quote is `E_LEX`.
  - Symbol atoms (maximal run of characters other than whitespace, `(`, `)`, `;`, `"`):
    - operators: `+`, `-`, `*`, `/`, `==`, `!=`, `<`, `<=`, `>`, `>=`
    - arrows: `->`, `=>`
    - keywords: `fn`, `let`, `if`, `ret`, `pre`, `post`, `example`, `cap`, `and`, `or`, `not`,
      `true`, `false`, `u32`, `i64`, `f64`, `bool`, `str`, `to-f64`
    - identifiers: `[A-Za-z_][A-Za-z0-9_]*`
    - any other atom is `E_IDENT` (for example `foo-bar`).
- A lone `-` is the binary minus operator; `-5` is a NUMBER token.

## 4. Grammar

```ebnf
module         = fn_def { fn_def } ;
fn_def         = "(" "fn" IDENT "(" [ param { param } ] ")" "->" type { clause } expr ")" ;
param          = "(" IDENT type ")" ;
type           = "u32" | "i64" | "f64" | "bool" | "str" ;
clause         = cap_clause | pre_clause | post_clause | example_clause ;
cap_clause     = "(" "cap" IDENT ")" ;
pre_clause     = "(" "pre" expr ")" ;
post_clause    = "(" "post" expr ")" ;
example_clause = "(" "example" { "(" IDENT literal ")" } "=>" literal ")" ;

expr           = literal | IDENT
               | "(" "let" "(" { "(" IDENT type expr ")" } ")" expr ")"
               | "(" "if" expr expr expr ")"
               | "(" "ret" expr ")"
               | "(" "and" expr expr ")" | "(" "or" expr expr ")" | "(" "not" expr ")"
               | "(" ("+" | "-" | "*" | "/") expr expr ")"
               | "(" ("==" | "!=" | "<" | "<=" | ">" | ">=") expr expr ")"
               | "(" "to-f64" expr ")" ;

literal        = NUMBER | "true" | "false" | STRING ;
```

Structural rules:
- A module with zero functions is `E_NO_FUNCTIONS`.
- Duplicate function names are `E_DUPLICATE_FN`.
- Twice the same clause kind for `cap` is `E_CAP_DUPLICATE`; any other wrong item count or
  malformed form is `E_SYNTAX`.
- Function clauses may appear in any order before the single body expression. A clause after
  the body or a second body expression is `E_SYNTAX`.
- Required clauses: exactly one `cap`, at least one `pre`, at least one `post`, at least one
  `example`. Missing ones produce `E_CAP_MISSING`, `E_PRE_MISSING`, `E_POST_MISSING`,
  `E_EXAMPLE_MISSING` respectively.
- Maximum S-expression nesting depth is 128 (counting nested parentheses); deeper input is
  `E_DEPTH`.
- Unbalanced or unexpected parentheses are `E_PAREN`.
- A list whose head is not one of the forms allowed at that position is `E_UNKNOWN_FORM`
  (for example `(while ...)` in an expression or `(call ...)`). A top-level form whose head is
  not `fn` is `E_SYNTAX`.

## 5. Names and identifiers

- Function names, parameter names, and `let` binding names use `[A-Za-z_][A-Za-z0-9_]*`.
- Reserved and rejected with `E_RESERVED_IDENT`: `result`, `unsafe`, and Rust keywords:
  `as`, `async`, `await`, `break`, `const`, `continue`, `crate`, `dyn`, `else`, `enum`,
  `extern`, `false`, `fn`, `for`, `if`, `impl`, `in`, `let`, `loop`, `match`, `mod`, `move`,
  `mut`, `pub`, `ref`, `return`, `self`, `Self`, `static`, `struct`, `super`, `trait`, `true`,
  `type`, `use`, `where`, `while`, `abstract`, `become`, `box`, `do`, `final`, `macro`,
  `override`, `priv`, `try`, `typeof`, `unsized`, `virtual`, `yield`.
- Duplicate parameter names or any reuse of a binding name within one function (parameters
  and all `let` bindings share one namespace) is `E_DUPLICATE_BINDING`.
- Type names and keywords cannot be used as identifiers (lexer already classifies them as keywords).

## 6. Types and static semantics

Types: `u32`, `i64`, `f64`, `bool`, `str`. `str` maps to Rust `&'static str`.

Scopes:
- `pre` clauses see only parameters. `post` clauses see parameters and `result` with the
  function return type. The body sees parameters and sequential `let` bindings.
- Unknown identifiers are `E_UNBOUND`.
- `let` bindings are sequential: each initializer is checked before its name enters scope;
  initializer types are checked against the annotated type.
- `let` with an empty binding list `(let () body)` is valid and equals `body`.

Inference and checking:
- Typing is bidirectional: function signatures, `let` annotations, `pre`/`post` (`bool`),
  `if` conditions (`bool`), and `example` literals provide expected types.
- Integer literals (`NUMBER` without `.`):
  - adopt the expected type when it is `u32`, `i64`, or `f64` (for `f64` the integer is
    converted to a float literal);
  - in an unconstrained position default to `i64`;
  - must fit the target range: `u32` 0..=4294967295, `i64` -9223372036854775808..=9223372036854775807;
  - out-of-range or non-numeric expected type is `E_LITERAL`.
- Float literals (with `.`) are always `f64`; any other expected type is `E_LITERAL`.
- Boolean literals are `bool`; string literals are `str`; mismatch with expected type is a
  type error (`E_TYPE`), except literal rules above.
- Numeric binary operators `+ - * /`: both operands have one numeric type in `{u32, i64, f64}`;
  a literal operand adopts the concrete type of the other operand; if both are unconstrained
  integer literals the type is `i64`; mixing two non-literal different numeric types or using
  `bool`/`str` is `E_TYPE`. Result type is the operand type. Integer `/` truncates toward zero;
  float `/` is IEEE 754.
- Ordering `< <= > >=`: both operands one numeric type (same literal adoption rules) → `bool`.
- Equality `== !=`: both operands the same type among `u32`, `i64`, `f64`, `bool`, `str` →
  `bool`. Float equality in generated Rust is `==`/`!=` (examples use tolerance).
- Boolean `and`, `or`: two `bool` operands → `bool`; `not`: one `bool` → `bool`.
- `(to-f64 e)`: `e` has type `u32`, `i64`, or `f64`; result `f64`. Other types are `E_TYPE`.
- `(if c t e)`: `c` is `bool`; branch types unify. A branch of type `Never` (from `ret`) unifies
  with any type; two `Never` branches give `Never`; otherwise both branches must have equal
  types, else `E_TYPE`.
- `(ret e)`: `e` must have the function return type (`E_TYPE` otherwise); the expression type
  is `Never`. Semantics: return `e` from the function after checking all postconditions on
  that returned value. A top-level body `(ret e)` is equivalent to body `e`.
- Function body type must equal the return type or be `Never`; otherwise `E_TYPE`.
- `pre` and `post` expressions must have type `bool`; otherwise `E_CONTRACT_TYPE`.
- No implicit numeric conversions other than integer-literal adoption and `to-f64`.

## 7. Examples

- Syntax: `(example (p1 lit1) (p2 lit2) ... => litResult)`.
- The parameter list must contain every function parameter exactly once, in declaration order;
  unknown, missing, duplicated, or out-of-order parameters are `E_EXAMPLE`.
- Each argument literal is checked against the parameter type; expected literal is checked
  against the return type (integer literal allowed for `f64`). Mismatch or out-of-range is
  `E_EXAMPLE`.
- Generated Rust emits one `#[test]` function per Prism function inside `#[cfg(test)] mod tests`,
  named `test_<fn_name>_examples`, containing one assertion per example:
  - for `f64`: `assert!((actual - expected).abs() < 1e-9, "example <n>");`
  - otherwise: `assert_eq!(actual, expected, "example <n>");`
- `test_count` in the manifest is the total number of example cases across all functions.

## 8. Capability security

- Every function declares exactly one `(cap <name>)`.
- v0.1 whitelist recognizes only `none` as executable.
- `fs_read` and `fs_write` are recognized names but return `E_CAP_UNSUPPORTED` with a hint
  that filesystem capabilities arrive in v0.2.
- Any other name returns `E_CAP_UNKNOWN`.
- The generated Rust contains no `unsafe` blocks, no `std::process`, `std::net`, `std::fs`,
  no FFI, and no networking or cryptography crates. Unbounded loops are impossible because the
  grammar has no loop forms.

## 9. Generated Rust contract

- First line is exactly `#![forbid(unsafe_code)]`.
- Output is deterministic for the same source (no timestamps, paths, random data).
- Functions are emitted in source order as `pub fn <name>(<param>: <type>, ...) -> <ret>`.
- Parameter and identifier names match source names (identifiers are Rust-safe by construction).
- Preconditions are emitted as `assert!(<cond>, "Precondition failed: <source expr>")` in
  declaration order before the body.
- Body evaluation and postconditions: the body runs with early `return` allowed for `ret`;
  the resulting value is bound to `result`, every postcondition becomes
  `assert!(<cond>, "Postcondition failed: <source expr>")`, then `result` is returned.
  Recommended codegen pattern that guarantees postconditions on early `ret`:

  ```rust
  pub fn f(x: u32) -> u32 {
      assert!(x > 0, "Precondition failed: (> x 0)");
      let result: u32 = (|| -> u32 { return x; })();
      assert!(result > 0, "Postcondition failed: (> result 0)");
      result
  }
  ```

- `(ret e)` inside generated code is `return <e>;`; ordinary expressions emit Rust expressions.
- `str` maps to `&'static str`; string literals are properly Rust-escaped.
- Generated code must compile with `rustc --test` with no errors and the generated tests must
  pass; avoid warnings where practical.

Example input `examples\accuracy.prism`:

```lisp
(fn accuracy ((hits u32) (total u32)) -> f64
  (cap none)
  (pre (> total 0))
  (post (and (>= result 0.0) (<= result 100.0)))
  (example (hits 50) (total 100) => 50.0)
  (example (hits 0) (total 10) => 0.0)
  (ret (* (/ (to-f64 hits) (to-f64 total)) 100.0)))
```

## 10. Build manifest

`prism build <src> -o <out.rs>` writes `<out.rs>.manifest.json` (sibling file whose name is the
output file name plus `.manifest.json`) with exactly these keys:

```json
{
  "schema_version": "1.0",
  "compiler_version": "0.1.0",
  "source_sha256": "<64 lowercase hex>",
  "rust_sha256": "<64 lowercase hex>",
  "functions": [
    {
      "name": "accuracy",
      "params": ["hits:u32", "total:u32"],
      "return_type": "f64",
      "capability": "none",
      "pre_count": 1,
      "post_count": 1,
      "example_count": 2
    }
  ],
  "test_count": 2
}
```

- `source_sha256` is the SHA-256 of the raw source file bytes; `rust_sha256` is the SHA-256 of
  the generated Rust file bytes (UTF-8, LF line endings).
- Functions are listed in source order; `capability` is the declared capability name.
- SHA-256 is implemented in `src\sha256.rs` without dependencies and tested against:
  - `""` → `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`
  - `"abc"` → `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`

## 11. GBNF export

`prism emit-gbnf` prints a static GBNF grammar for v0.1. Requirements:
- at least 500 characters, starts with a `root ::=` rule and defines named rules for module,
  function, param, type, clause, expression, literal, identifier, number, string;
- mentions `fn`, `let`, `if`, `ret`, `pre`, `post`, `example`, `cap`, `and`, `or`, `not`,
  `to-f64`, types `u32`, `i64`, `f64`, `bool`, `str`, operators `+`, `-`, `*`, `/`, `==`,
  `!=`, `<`, `<=`, `>`, `>=`, and arrows `->`, `=>`;
- no placeholders, no external files required.

## 12. Training handoff kit (EXTENSION; not included in this public snapshot)

The original MVP also described an internal directory `training\`; it is omitted from this
public repository. The historical contract for that kit was:

- `README.md` — runbook: generate dataset locally, verify it, connect the remote host over
  Tailscale, sync with SSH/SCP, create Python 3.12 environment with `uv`, install
  `requirements.txt`, run QLoRA then GRPO. Explains hardware target (RTX 3060 Ti 8 GB VRAM,
  32 GB RAM) and that training runs only on the remote host.
- `dataset_format.md` — JSONL, one object per line with exactly keys `id`, `task`, `reasoning`,
  `prism` (all non-empty strings; `id` unique within a file); `prism` is a complete Prism-IR
  module.
- `generate_dataset.py` — Python 3.10+ standard library only; CLI:
  `--input <raw.jsonl> --output <verified.jsonl> --rejects <rejects.jsonl> --prism <path-to-prism>`;
  validates schema, runs `<prism> check <temp.prism>` for each record, writes accepted records
  unchanged and rejected records as `{"id":..., "reason":..., "code":...}`, prints
  `{"total":N,"accepted":N,"rejected":N}` to stdout; deterministic; no network; exit 2 on
  usage/I/O error.
- `reward_grpo.py` — standard library only; exposes
  `verification_reward(completions, prompts=None, prism_bin=None, timeout_s=5.0) -> list[float]`;
  extracts a program from a completion (whole text, or the first fenced code block, or the
  substring from the first `(fn `), runs `<prism> check`, returns `1.0` on exit 0 with
  `{"status":"ok"}`, else `0.0`; returns `0.0` for all completions when the binary is missing.
- `train_qlora.py` — complete Unsloth QLoRA script; third-party imports happen inside `main()`
  so `python -m py_compile` passes without installed dependencies; CLI arguments
  `--dataset`, `--model`, `--output-dir`, `--max-steps`, `--learning-rate`; loads the JSONL
  `prism` field as text, formats a simple prompt/completion pair, applies 4-bit quantization,
  gradient checkpointing, LoRA, and saves the adapter.
- `requirements.txt` — lists `torch`, `unsloth`, `transformers`, `trl`, `peft`,
  `bitsandbytes`, `datasets`, `accelerate`.
- `sync_dataset.ps1` — PowerShell; reads `PRISM_TRAIN_HOST`, `PRISM_TRAIN_USER`,
  `PRISM_TRAIN_DIR`, optional `PRISM_TRAIN_PORT` (default 22); validates presence of `tailscale`,
  `ssh`, `scp`; confirms `tailscale status` lists the host; creates remote directory and copies
  dataset, `prism.exe`, and `training` scripts via `scp`; no deletions; exits nonzero with a
  clear message on missing variables/tools or failed commands.

Training is never executed locally or from the MVP verification script; only syntax/parse
checks are run (`python -m py_compile`, PowerShell parser).

## 13. Error code table

| Code | Meaning |
|---|---|
| `E_LEX` | Invalid token, unterminated string, bad escape, bad number |
| `E_IDENT` | Malformed identifier atom or invalid character run |
| `E_PAREN` | Unbalanced or unexpected parenthesis |
| `E_SYNTAX` | Malformed form, wrong item count, clause after body, bad top-level form |
| `E_DEPTH` | Nesting depth exceeds 128 |
| `E_UNKNOWN_FORM` | Unknown list form in expression position |
| `E_NO_FUNCTIONS` | Module contains no functions |
| `E_DUPLICATE_FN` | Duplicate function name |
| `E_RESERVED_IDENT` | Reserved name or Rust keyword used as identifier |
| `E_DUPLICATE_BINDING` | Duplicate parameter or `let` binding name |
| `E_UNBOUND` | Unknown identifier |
| `E_TYPE` | General type mismatch |
| `E_LITERAL` | Literal out of range or incompatible with expected type |
| `E_CONTRACT_TYPE` | `pre` or `post` expression is not `bool` |
| `E_CAP_MISSING` | Missing `(cap ...)` clause |
| `E_CAP_DUPLICATE` | More than one `(cap ...)` clause |
| `E_CAP_UNSUPPORTED` | Recognized capability not supported in v0.1 (`fs_read`, `fs_write`) |
| `E_CAP_UNKNOWN` | Unknown capability name |
| `E_PRE_MISSING` | No `(pre ...)` clause |
| `E_POST_MISSING` | No `(post ...)` clause |
| `E_EXAMPLE_MISSING` | No `(example ...)` clause |
| `E_EXAMPLE` | Malformed example, parameter mismatch, or example literal type error |
| `E_IO` | File read/write error |
| `E_USAGE` | CLI usage error |
| `E_INTERNAL` | Internal compiler invariant violation |

## 14. Acceptance

The repository is complete for v0.1 when `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1`
exits 0 with all checks `PASS` and `tasks.md` is updated with real evidence. Minimum test
suite: at least 24 passing tests across module unit tests and `tests\` integration tests,
covering every expression form, every error family, JSON escaping, SHA-256 vectors, manifest
values, example generation, CLI exit codes, and GBNF output.
