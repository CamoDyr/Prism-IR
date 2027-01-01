# Prism-IR v1.0.0 - Normative Language and Toolchain Specification

This document is the normative specification for the Prism-IR v1.0 development line.
It extends the cumulative v0.9.0 specification (`docs/SPEC_v0.9.md`). For the `v09`
profile the older document remains normative and the v0.9.0 behavior is unchanged. For
the `v10` and `sw-gb` profiles this document wins wherever the two differ.

Product version: **v1.0.0**. Profiles: `v09` (default), `v10`, `sw-gb` (Static &
Witnessed - Guaranteed Bounds, also referred to as S&W GB). The compiler core keeps its
zero-external-crate policy, every `src/*.rs` file stays at most 300 lines, and generated
Rust keeps `#![forbid(unsafe_code)]`.

## 1. Compatibility and profile defaults

- `v09` is the default profile for every CLI command. It is a frozen compatibility
  profile: the v0.9.0 grammar, type system, value-returning ABI, runtime panic behavior,
  diagnostics `R01..R22`, generated Rust/Python, and manifest schema are unchanged.
- `prism emit-gbnf` with no flags is byte-for-byte identical to v0.9.0. The committed
  v0.9.0 GBNF files and their hashes do not change.
- New syntax from this specification is available only in `v10` and `sw-gb` unless a
  construct already existed in v0.9.0. Using new syntax in `v09` is rejected by the
  normal unknown-form/type diagnostics.
- Selection is explicit with `--profile v09|v10|sw-gb` on `check`, `build`, `explain`,
  `audit`, and `emit-gbnf`. `prism build` also accepts `--target rust|python|rust-nostd`
  (default `rust` unless required by the profile).
- `rust-nostd` is valid only with `--profile sw-gb`. Using `--target rust-nostd` outside
  `sw-gb`, or `--target python` inside `sw-gb`, returns `E_PROFILE_TARGET`.
- Existing CLI, MCP, `prism shell`, and PrismBench invocations without `--profile` keep
  the `v09` behavior.

| Profile | Purpose | Targets | Runtime ABI/errors | Rules |
|---|---|---|---|---|
| `v09` (default) | v0.9.0 compatibility | Rust std, Python | Value return; deterministic panic on runtime errors | `R01..R22` |
| `v10` | v1.0 types, arrays, bytes, casts | Rust std, Python | Value return; deterministic panic on runtime errors | `R01..R28` |
| `sw-gb` | High-assurance pure computation | Rust `no_std` only (`rust-nostd`) | `Result<T, PrismError>`; no panic, heap, or unsafe | `R01..R28` |

## 2. Lexical additions and types

The scalar types are:

```text
u8  u16  u32  u64  i32  i64  f64  bool
```

Their ranges are the usual exact integer ranges: `u8` `0..=255`, `u16` `0..=65535`,
`u32` `0..=4294967295`, `u64` `0..=18446744073709551615`, `i32`
`-2147483648..=2147483647`, `i64` `-9223372036854775808..=9223372036854775807`;
`f64` is IEEE-754 binary64.

Additional types in `v10` and `sw-gb`:

- `(arr T N)` - one-dimensional immutable array with static capacity `N`.
- `(bytes N)` - immutable byte sequence with static capacity `N`.
- `bytes` - only in `v10`, an alias for `(bytes 1048576)`.
- `str` - the existing v0.9.0 string type in `v09` and `v10`; forbidden in `sw-gb`.

Byte literals use the form `b"..."` with the same escape syntax as strings. A byte
literal is an immutable sequence of bytes with `0..=N` length when checked against a
`(bytes N)` type. A literal longer than its capacity or a capacity outside
`1..=1048576` is `E_BYTES_CAP`. The `b"..."` syntax is not available in `v09`.

### 2.1 Array types and element restrictions

- `(arr T N)` requires a literal integer `N` with `1 <= N <= 1024`; otherwise
  `E_ARRAY_LEN`.
- `T` must be one of the scalar types `u8 | u16 | u32 | u64 | i32 | i64 | f64 | bool`
  (`Copy + Default`).
- Arrays are strictly one-dimensional. Any `arr` inside `T`, including nested type
  forms, is `E_ARRAY_NESTED`.
- `str`, `bytes`, and any non-scalar type inside an array are `E_ARRAY_ELEM`.
- `N = 0` is never a valid array capacity (`E_ARRAY_LEN`).

### 2.2 Array runtime representation

In both generated Rust profiles (`v10` and `sw-gb`) an array value is represented
inline, without `Option` tags:

```rust
pub struct PrismArr<T, const N: usize> {
    data: [T; N],
    len: u32,
}
```

- `T` is restricted as in section 2.1, so every `T` is `Copy + Default`.
- Unused slots `data[len..N]` are initialized with `T::default()` (`0`, `0.0`, or
  `false`) and are never observable through language operations.
- `0 <= len <= N` and `len <= 1024` are invariants.
- Every operation reads only `data[0..len]`. `get-or` checks `idx < len` before indexing.
- `map`, `filter`, `set-or`, and construction preserve the invariant and keep the unused
  tail at `T::default()`.
- `PrismArr` is a value type (`Copy` when `T: Copy`); transfers by value copy the value.
  Code generation may use shared references internally only when the observable
  semantics and the static stack accounting of section 6 remain identical.

## 3. Constructors and array operations

### 3.1 Expected-type propagation

Types are checked bidirectionally. When an expression has an expected type, that type is
propagated into:

- the initializer of a `let` binding with an explicit type;
- function and callback-call arguments;
- a function body and every `ret` expression from the declared return type;
- branches of `if` after branch unification with the surrounding expected type;
- the operands of `set-or`, `map`, `filter`, and `fold` as required by their signatures.

Empty array constructors rely on this expected type (section 3.3).

### 3.2 Array literal constructors

- `(array e1 ... eK)` has capacity and logical length `K`.
  - `K` must satisfy `1 <= K <= 1024`; `(array)` with no elements is `E_ARRAY_LEN`, and
    `K > 1024` is `E_ARRAY_LEN`.
  - All elements must unify to the same scalar element type `T`.
  - If an expected type `(arr T' N')` is present, `N'` must equal `K`; a capacity
    mismatch is `E_TYPE` (use `array-cap` when logical length must be smaller than
    capacity). Element types must match `T'`.
  - Without an expected type, `T` is inferred from the elements using the existing
    literal inference rules of v0.9.0 for `u32`/`i64`; new integer types require an
    expected type (or another explicit type context).
- `(array-cap N e1 ... eK)` has static capacity `N` and logical length `K`.
  - `N` is a literal and must satisfy `1 <= N <= 1024`; otherwise `E_ARRAY_LEN`.
  - `0 <= K <= N`; `K > N` is `E_ARRAY_LEN`.
  - If `K > 0`, `T` is inferred from elements when no expected type is present, or
    checked against the expected type; conflicting element types are `E_TYPE`.
  - If `K == 0` (`(array-cap N)`), `T` must come from an expected-type context listed in
    section 3.1. If no such context exists, the construct is rejected with `E_TYPE`.
    `(array-cap 0)` is `E_ARRAY_LEN`.
  - The `K` supplied elements occupy `data[0..K]`; slots `K..N` are `T::default()`.

Integer literals in arrays are range-checked against the target element type; an
out-of-range literal is `E_LITERAL`.

### 3.3 Operations

All array indices and lengths are `u32`. No operation panics or traps on an
out-of-range index.

| Form | Types | Semantics |
|---|---|---|
| `(len a)` | `a: (arr T N)` -> `u32` | Logical length `len` (`0..=N`) |
| `(get-or a idx default)` | `idx: u32`, `default: T` -> `T` | `a[idx]` if `idx < len`, otherwise `default` |
| `(set-or a idx val)` | `idx: u32`, `val: T` -> `(arr T N)` | If `idx < len`, replace; if `idx == len` and `len < N`, append; otherwise return `a` unchanged |
| `(map f a)` | `f: (T) -> U` pure named function -> `(arr U N)` | Apply `f` to `data[0..len]` in order; same logical length; unused tail is `U::default()` |
| `(filter p a)` | `p: (T) -> bool` pure named function -> `(arr T N)` | Keep elements for which `p` is true, preserving order; new logical length is the number kept; unused tail is `T::default()` |
| `(fold f init a)` | `f: (A, T) -> A` pure named function, `init: A` -> `A` | Left fold over `data[0..len]` in index order starting from `init` |

Callback rules for `map`, `filter`, and `fold`:

- `f`/`p` is a named function symbol defined in the module or imported through
  `(use ...)`; unknown names are `E_UNKNOWN_FN`.
- The referenced function must declare `(cap none)` and must not call effectful
  functions. A non-pure callback is `E_CAP_DENIED` in `v10` and `E_SW_GB_CAP` in
  `sw-gb`.
- Lambdas, closures, and first-class function values are not part of v1.0.
- Callback calls participate in the existing acyclic call-graph rules (`E_RECURSION`,
  `E_CALL_CYCLE`) and each callback invocation charges the callback's own fuel.
- In `sw-gb`, a callback failure propagates immediately as `Err(PrismError::...)`; a
  partially produced array is never observed.

## 4. Bytes operations

`(bytes N)` requires a literal `N` with `1 <= N <= 1048576`; otherwise `E_BYTES_CAP`.
A `bytes` value has an immutable logical length `0 <= len <= N`.

Representations:

- `v10`: `bytes`/`(bytes N)` values are immutable byte sequences using
  `Cow<'static, [u8]>` with a static capacity bound `N` (the bare `bytes` alias has
  capacity `1048576`). Dynamic values require the standard library allocator as in
  existing `str` code generation.
- `sw-gb`: only explicit `(bytes N)` is allowed; it is inline and allocation-free:

```rust
pub struct PrismBytes<const N: usize> {
    data: [u8; N],
    len: u32,
}
```

Unused slots are zero bytes and are never observable. `str` is rejected in `sw-gb` with
`E_SW_GB_TYPE`; bare `bytes` in `sw-gb` is rejected with `E_BYTES_CAP`. Only explicit
`(bytes N)` and `b"..."` literals are available there.

Operations:

| Form | Types | Semantics |
|---|---|---|
| `(bytes-len b)` | `b: (bytes N)` -> `u32` | Logical byte length `0..=N` |
| `(byte-at-or b idx default)` | `idx: u32`, `default: u8` -> `u8` | Byte `b[idx]` if `idx < len`, otherwise `default` |

Byte literals assigned to `(bytes N)` must have length at most `N`; otherwise
`E_BYTES_CAP`. No implicit conversion exists between `str`, `bytes`, and arrays.

## 5. Integer arithmetic and conversions

### 5.1 Arithmetic and typing

- No implicit casts exist between different numeric types. Mixed arithmetic or
  comparison operands with different types are `E_TYPE`.
- `+ - * /` and comparisons operate on two operands of the same numeric type. Integer
  operations are checked; overflow and division by zero are deterministic errors.
- `f64` follows IEEE-754 arithmetic, including `NaN` and infinities; `f64` division by
  zero follows IEEE-754, not integer error handling.
- In `v10`, integer overflow/division by zero panics deterministically with the existing
  `Prism-IR ... failure` style. In `sw-gb`, arithmetic overflow returns
  `Err(PrismError::Overflow)` and division by zero returns
  `Err(PrismError::DivisionByZero)`.

### 5.2 Explicit conversions

The complete conversion operator set is:

```text
to-u8   to-u16   to-u32   to-u64
to-i32  to-i64   to-f64
```

Each operator is written `(to-<target> expr)` and accepts any numeric type (`u8`, `u16`,
`u32`, `u64`, `i32`, `i64`, `f64`) as source; a same-type conversion is the identity.
Non-numeric arguments are `E_TYPE`.

Semantics:

- Integer to integer: if the source value is inside the target type's range, the result
  is exact; otherwise it is an overflow error. Bits are never silently truncated.
- `f64` to integer:
  - compute the mathematical truncation toward zero first;
  - `NaN`, `+Inf`, `-Inf`, and values whose truncated value is outside the target range
    are overflow errors;
  - for example `-0.9` truncates to `0` and is accepted by unsigned targets, while
    `256.0` is rejected by `to-u8`;
  - implementations must not use a raw Rust `as` cast for `f64 -> integer`, because Rust
    saturates out-of-range values and maps `NaN` to zero. Generation must use a safe
    bounds-checked helper.
- Integer to `f64` uses IEEE-754 conversion and never overflows (large integers may
  round to the nearest representable `f64`); `f64` to `f64` preserves `NaN` and
  infinities.
- Overflow behavior: deterministic panic in `v10`, `Err(PrismError::Overflow)` in
  `sw-gb`.

### 5.3 `PrismError` and the `sw-gb` result ABI

`sw-gb` uses this exact error enum:

```rust
pub enum PrismError {
    Overflow,
    DivisionByZero,
    FuelExhausted,
    DepthExceeded,
    Precondition,
    Postcondition,
}
```

- Every generated `sw-gb` user function returns `Result<T, PrismError>` even though its
  source signature still declares `-> T`.
- Precondition failure returns `Err(PrismError::Precondition)`; postcondition failure
  returns `Err(PrismError::Postcondition)`.
- Fuel exhaustion returns `Err(PrismError::FuelExhausted)`; depth exhaustion (if a
  guarded call path reaches the profile limit) returns `Err(PrismError::DepthExceeded)`.
- Errors propagate with `?`-equivalent control flow. Generated user functions contain no
  `panic!`, `unwrap`, `expect`, or `unsafe`.
- Examples in `sw-gb` are host-side checks that expect `Ok(expected_value)`. The
  `no_std` artifact itself contains no allocator and no standard-library test runtime;
  test execution uses a separate host harness outside the generated `#![no_std]`
  module.
- Basic `f64` arithmetic, comparisons, and checked conversions are available in
  `sw-gb`; standard-library-only transcendental functions and formatting are outside
  the v1.0 `sw-gb` subset.

## 6. Taint, fuel, and static memory bounds

### 6.1 Coarse container taint

The taint lattice and path/control rules of v0.9.0 remain in force (`E_TAINT_PATH`,
`E_TAINT_IMPLICIT`). Containers use a coarse rule:

- If any element of an array or byte sequence is derived from `read-file`, `exec`, or
  any other tainted source, the **entire array/bytes value and its logical length** are
  tainted.
- `len`, `bytes-len`, and length-returning operations propagate taint from the container.
- `get-or`/`byte-at-or`: the result is tainted if the container, index, or default is
  tainted.
- `set-or`: the result is tainted if the original array, index, or value is tainted.
- `map`: the result is tainted if the input array is tainted or the callback result is
  tainted for any tainted input.
- `filter`: the result is tainted if the input array is tainted or the predicate result
  depends on tainted data.
- `fold`: the result is tainted if the initial accumulator, input array, or any step
  result is tainted.
- Taint propagates through explicit conversions and arithmetic; no implicit
  declassification exists. Using a tainted value as a filesystem path or as a condition
  controlling a write remains `E_TAINT_PATH` / `E_TAINT_IMPLICIT` in profiles that
  allow such operations.
- `sw-gb` forbids all filesystem/exec capabilities, so it has no language-level taint
  sources; the taint rules still apply to any future host-supplied tainted values and
  are checked by the same analyzer.

### 6.2 Fuel

- `len`, `get-or`, `set-or`, `bytes-len`, and `byte-at-or` charge 1 fuel per evaluation.
- `map`, `filter`, and `fold` charge 1 fuel at entry plus 1 fuel per element visited
  before invoking the callback; each callback invocation charges its own function fuel
  as usual.
- Fuel is charged before reading the corresponding element or byte, so exhaustion is
  deterministic.
- On exhaustion: `v10` keeps the deterministic v0.9.0 failure behavior; `sw-gb` returns
  `Err(PrismError::FuelExhausted)` without panic.

### 6.3 `sw-gb` static stack budget

All `sw-gb` values are inline; there is no heap, `alloc`, `Vec`, `String`, or `Box`.
The profile enforces `SW_GB_MAX_STACK_BYTES = 65536` bytes for every call chain.

The static accounting includes all of the following, using a conservative worst-case
frame size:

- function parameters, including arrays/bytes/scalars passed by value;
- all local `let` bindings;
- the return value slot and function result temporaries;
- temporaries created by `array`, `array-cap`, `map`, `filter`, `fold`, `set-or`,
  casts, and other expressions;
- copies made when a value is passed by value across calls.

The local call graph and import graph are acyclic (`E_RECURSION`, `E_CALL_CYCLE`), so
the worst-case summed chain from an entry function is finite. If any call chain can
exceed `65536` bytes, compilation fails with `E_STACK_BUDGET` and the diagnostic names
the function and the estimated byte count. `v10` keeps the standard-library runtime and
does not apply this profile budget, but arrays are still inline and nested arrays remain
forbidden.

## 7. `sw-gb` profile contract

`sw-gb` is the Static & Witnessed - Guaranteed Bounds profile:

- Target is Rust `no_std` only: generated code starts with `#![no_std]` and
  `#![forbid(unsafe_code)]`, uses no allocator or external crate, and contains no panic
  paths in user-code compilation. Compilation is via `--target rust-nostd`.
- Capabilities: only `(cap none)` is allowed. Any `read-file`, `write-file`,
  `append-file`, `file-exists`, filesystem capability, or external-process capability is
  rejected with `E_SW_GB_CAP`. Consequently the Windows D1 filesystem-hardlink residual
  does not exist in `sw-gb`; for `v10`, any file-identity hardening is provided by a
  host trait or external audited runtime shim, never by `unsafe` in generated code.
- Types: `str` is rejected with `E_SW_GB_TYPE`; bare `bytes` is rejected with
  `E_BYTES_CAP`; only `(bytes N)` (`1 <= N <= 1048576`) and `b"..."` literals are
  available. All numeric types, arrays, and conversions follow sections 2-5.
- Contracts: every function must explicitly contain at least one `(pre ...)` and one
  `(post ...)` clause. Missing contracts in `sw-gb` are `E_SW_GB_CONTRACT` (the v0.9.0
  `E_PRE_MISSING`/`E_POST_MISSING` codes remain for `v09`/`v10`).
- No `panic!`, `unwrap`, `expect`, `unsafe`, `alloc`, or standard-library I/O is
  emitted in the `no_std` artifact. Errors are returned as `Result<T, PrismError>`;
  examples are checked by a host-side harness.
- Callbacks are named pure `cap none` functions (including imported functions), as in
  section 3.3, and callback errors propagate immediately.

### 7.1 New error codes

The following codes are added in v1.0 and use the existing deterministic diagnostic JSON
shape (same fields and ordering guarantees as v0.9.0):

| Code | Meaning |
|---|---|
| `E_ARRAY_NESTED` | Nested `arr` type or array used as an array element |
| `E_ARRAY_LEN` | Invalid array capacity/length (`N`/`K` out of range, `(array)` with `K=0`, `(array-cap 0)`) |
| `E_ARRAY_ELEM` | Disallowed non-scalar array element type |
| `E_BYTES_CAP` | Invalid/missing byte capacity, oversized byte literal, or bare `bytes` in `sw-gb` |
| `E_STACK_BUDGET` | `sw-gb` call-chain stack accounting exceeds 65536 bytes |
| `E_DIAG_LIMIT` | More than 128 v10 checker diagnostics were produced; output is bounded with this summary diagnostic |
| `E_SW_GB_CONTRACT` | Missing required explicit `pre`/`post` contract in `sw-gb` |
| `E_SW_GB_CAP` | Non-`none` capability, I/O, or impure callback in `sw-gb` |
| `E_SW_GB_TYPE` | Forbidden type in `sw-gb` (notably `str`) |
| `E_PROFILE_TARGET` | Target/profile mismatch, e.g. `rust-nostd` outside `sw-gb` or `python` in `sw-gb` |

Existing codes remain in use, including `E_TYPE` for type-inference/type-mismatch
errors (for example an untyped empty `(array-cap N)`), `E_UNKNOWN_FN` for unknown
callbacks, `E_LITERAL` for out-of-range literals, `E_CAP_DENIED`, `E_TAINT_PATH`,
`E_TAINT_IMPLICIT`, `E_RECURSION`, `E_CALL_CYCLE`, and `E_PROFILE_TARGET` as listed
above. Diagnostics from `prism check --diag-mode compact` keep the v0.9.0 JSON schema
and add these codes without changing existing code semantics.

## 8. Safety rules R23..R28

The v0.9.0 rules `R01..R22` remain unchanged. Profiles `v10` and `sw-gb` additionally
trace:

| Rule | Scope | Required checks |
|---|---|---|
| `R23` | Array shape and limits | One-dimensional `(arr T N)`, scalar element restriction, `1 <= N <= 1024`; `E_ARRAY_NESTED`, `E_ARRAY_LEN`, `E_ARRAY_ELEM` |
| `R24` | Total array/bytes operations and typing | Constructors, expected-type inference, empty `array-cap` rules, bounds-safe `get-or`/`set-or`/`bytes`/`byte-at-or`, capacity preservation; `E_TYPE`, `E_ARRAY_LEN`, `E_BYTES_CAP` |
| `R25` | Container taint containment | Coarse whole-container and length taint, taint through indexes/defaults/callbacks/folds, no declassification; `E_TAINT_PATH`, `E_TAINT_IMPLICIT` |
| `R26` | Fuel bounds | Per-operation and per-element/byte fuel charges for arrays/bytes/map/filter/fold; `PrismError::FuelExhausted` in `sw-gb`, deterministic failure in `v10` |
| `R27` | Static memory/stack bounds | Inline `PrismArr`/`PrismBytes`, `T::default()` tail, no heap in `sw-gb`, conservative 65536-byte call-chain accounting including parameters/locals/returns/temporaries/copies; `E_STACK_BUDGET` |
| `R28` | S&W GB profile contract | Only `cap none` (`E_SW_GB_CAP`), `str` forbidden (`E_SW_GB_TYPE`), explicit contracts (`E_SW_GB_CONTRACT`), `Result<T, PrismError>` ABI, no panic/alloc/unsafe, profile-target checks (`E_PROFILE_TARGET`) |

`v09` continues to report only `R01..R22`. `prism explain` / `prism audit --trace` for
`v10`/`sw-gb` include the additional rule trace deterministically; `v09` reports remain
unchanged.

## 9. CLI, GBNF, and verification

New CLI forms:

```text
prism check <file.prism> --profile v09|v10|sw-gb [--lib-dir <dir>] [--diag-mode compact|full]
prism build <file.prism> --profile v09|v10|sw-gb --target rust|python|rust-nostd -o <out>
prism emit-gbnf --profile v09|v10|sw-gb
prism explain <file.prism> --profile v09|v10|sw-gb ...
prism audit --trace <file.prism> --profile v09|v10|sw-gb ...
```

- No-flag `prism emit-gbnf` and `--profile v09` emit the unchanged v0.9.0 grammar.
- `--profile v10` emits the full v1.0 grammar with the new integer types, arrays,
  `(bytes N)`, byte literals, `array`/`array-cap`, array/bytes operations, and
  conversion forms.
- `--profile sw-gb` emits the strict S&W GB subset: no `str`, no bare `bytes`, no
  filesystem capabilities/forms, and only the v1.0 constructs permitted by section 7
  (semantic checks remain mandatory in the compiler).
- GBNF changes must be deterministic and covered by golden tests; the v0.9.0 golden
  grammar bytes and hashes are never edited.

Verification requirements for the v1.0 development line:

- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --all-targets`, and `scripts/verify.ps1` must pass on `v1.0-dev`.
- The 170 v0.9.0 regression tests and 22 `verify.ps1` checks remain green; new profile,
  array, bytes, conversion, stack-budget, GBNF-golden, and red-team tests are added in
  Phases 2-4.
- Every `src/*.rs` stays at most 300 lines, `Cargo.toml` has zero external crates, and
  generated Rust compiles with `-D warnings` and `#![forbid(unsafe_code)]` (`sw-gb` also
  with `#![no_std]` and no allocator).
- The v0.9.0 release tag and release assets are not modified by this specification.

### 9.1 Examples, names, catalog, outputs, manifest, and rule status

- Every function requires at least one `(example ...)`; one example is sufficient
  (training data may use two or more). Example arguments must list every parameter
  exactly once in declaration order with literal values. Duplicate examples and
  examples with identical literal arguments but different expected values are
  `E_EXAMPLE`; zero examples are `E_EXAMPLE_MISSING`.
- Generated Rust/Python names are allocated after seeding the runtime namespace
  (`fuel`, `prism_charge`, `prism_panic`, other `prism_*`/`Prism*`/`PRISM_*`/
  `_prism_*` names). User functions, parameters, and `let` bindings with such names
  are mangled; using one as an import alias is `E_RESERVED_IDENT`.
- `prism catalog --lib-dir <dir>` rejects invalid library entries instead of
  skipping them: uppercase `.PRISM`, non-regular `.prism` entries, hardlinks,
  invalid names/exports, and libraries failing capability/type/contract/example
  checks are errors (`E_IMPORT` for catalog-entry problems). Only lowercase
  `.prism` regular files are catalog libraries. A catalog scan therefore never
  accepts a hardlinked entry, while `use` loading during `check`/`build`/`explain`
  enforces containment by canonical path (`--lib-dir` prefix after
  `fs::canonicalize`, escaping symlinks rejected) rather than by link count.
- `--force` only permits replacing an existing ordinary output. It never overrides
  protected project/secret paths, the source file, `--lib-dir` libraries (matched
  case-insensitively, including `.PRISM`), duplicate outputs (case-insensitive on
  case-insensitive filesystems), hardlinked outputs, or an output aliasing its
  manifest. Snapshot cleanup/prune failures are reported with the retained
  snapshot path instead of being silently ignored.
- `prism undo` only restores snapshots registered in `.prism_backup/registry.txt`
  outside the run directory, with a SHA-256 digest over the snapshot metadata and
  payloads. Forged, tampered, duplicate-target, hardlinked, or legacy unregistered
  snapshots are rejected without changing targets.
- Manifest schema `1.1` always contains `profile`, `target`, `source_sha256`, and
  `code_sha256` (hash of the generated artifact for the selected target).
  `rust_sha256` is present only for Rust targets and equals `code_sha256` there;
  Python manifests have `"target":"python"` and no `rust_sha256` field.
- Explain `actual_io` has direct semantics: it lists I/O forms syntactically present
  in that function's body, not I/O reached transitively through callees. Capability
  enforcement itself remains transitive through the call graph.
- Rule statuses are `pass`, `fail`, `blocked` (compilation diagnostics prevent
  evaluation), and `not_evaluated` (the current command/profile does not establish
  the rule). For `v10`/`sw-gb`, `R18` (runtime sandbox-quota parity) and `R21`
  (repository dependency/line-budget verification) are `not_evaluated` during
  compilation; `R17`/`R19`/`R20`/`R22` are `not_evaluated` for plain `check` and are
  evaluated from the generated artifact/manifest by `build`/`explain`. `R28` is
  `not_evaluated` outside `sw-gb`. `v09` keeps its frozen `R01..R22` report.

## 10. Normative examples

```lisp
; v10/sw-gb: capacity 8, logical length 0, element type u8 from expected type
(let ((empty (arr u8 8) (array-cap 8)))
  (len empty)) ; => 0

; v10/sw-gb: capacity 8, logical length 4; unused slots are 0u32
(let ((a (arr u32 8) (array-cap 8 1 2 3 4)))
  (get-or a 99 0)) ; => 0, no panic

; v10/sw-gb: byte buffer with capacity 4 and logical length 2
(let ((h (bytes 4) b"AB"))
  (byte-at-or h 1 0)) ; => 66 ('B')

; v10/sw-gb: explicit checked conversion; 300 is rejected by to-u8 (overflow)
(to-u16 300)

; invalid: (array) has N = K = 0 -> E_ARRAY_LEN
; invalid: (array-cap 8) without an expected type -> E_TYPE
; invalid: (arr (arr u8 2) 4) -> E_ARRAY_NESTED
; invalid: (arr str 4) or (arr bytes 4) -> E_ARRAY_ELEM
; invalid: in sw-gb, str -> E_SW_GB_TYPE; bare bytes -> E_BYTES_CAP
; invalid: in sw-gb, (cap fs_read)/(read-file ...) -> E_SW_GB_CAP
; invalid: in sw-gb, missing (pre ...) or (post ...) -> E_SW_GB_CONTRACT

; sw-gb: pure callback and total array operation
(fn add-acc ((acc u64) (x u32)) -> u64
  (cap none)
  (pre true)
  (post true)
  (example (acc 0) (x 1) => 1)
  (+ acc (to-u64 x)))

(fn sum4 ((a (arr u32 4))) -> u64
  (cap none)
  (pre true)
  (post true)
  (example (a (array-cap 4 1 2 3 4)) => 10)
  (fold add-acc 0 a))
```

In `sw-gb`, the last example is compiled as a host-side check expecting
`Ok(10)`. In `v10`, the same source uses the value-returning ABI with deterministic
runtime failure on contract/overflow errors.
