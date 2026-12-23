# Prism-IR v0.3 — Composition: Intra-Module Calls and Bounded Loops

Status: normative addendum to `docs\SPEC_v0.1.md` and `docs\SPEC_v0.2.md` for branch
`v0.3-composition`. Everything in v0.1 and v0.2 remains valid unless extended below.
The compiler version is `0.3.0`; the manifest `schema_version` remains `"1.0"`.

## 1. Scope

v0.3 adds two composition forms inside a single module:

- `(call fn arg...)` — deterministic intra-module function call.
- `(loop_bounded ((i u32|i64) start end) ((acc type) init) (max_steps N) step)` —
  bounded accumulator loop with a runtime iteration guard.

There are no imports, exports, libraries, FFI, closures, recursion, mutation outside
`loop_bounded`, or unbounded `while`/loop forms. Contracts `pre`/`post` stay pure.

## 2. Calls

Syntax: `(call fn_name arg1 arg2 ...)`; zero arguments is `(call fn_name)`.
`fn_name` must be an identifier naming a function declared in the same module.
Signatures are collected for every function before any body is type-checked, so a call
may resolve to a function declared later in the file.

Static rules and diagnostics:

| Rule | Diagnostic |
|---|---|
| Callee exists in this module | `E_UNKNOWN_FN` |
| Argument count equals parameter count | `E_CALL_ARITY` |
| Each argument matches its parameter type exactly | `E_TYPE` (plus existing literal rules) |
| Calls are forbidden inside `pre`/`post` | `E_CALL_IN_CONTRACT` |
| No direct, mutual, or longer call cycles | `E_RECURSION` |
| Caller capability covers callee capability | `E_CAP_DENIED` |

Capability propagation uses the lattice `none < fs_read < fs_write`: a function with
`(cap C)` may call only functions whose capability is `<= C`. Thus `none` calls only
`none`, `fs_read` may call `none`/`fs_read`, and `fs_write` may call any capability.
A call to a function that performs filesystem operations therefore requires a
sufficient caller capability even though the caller does not spell the I/O form itself.
Recursion detection builds the module call graph over all call expressions in function
bodies (including call arguments and loop components) and rejects every cycle with the
cycle path in the diagnostic message.

The result type of `(call f ...)` is the declared return type of `f`.

## 3. Bounded Loops

Syntax:

```lisp
(loop_bounded ((i u32) start end)
              ((acc i64) init_expr)
              (max_steps 1000)
              step_expr)
```

- `(i type)` declares the loop index; `type` must be `u32` or `i64` (`E_TYPE`).
- `start` and `end` are expressions must have the index type (`E_TYPE`). `start`/`end`
  are evaluated once in the enclosing scope; the loop iterates `i` over `start..end`
  (end exclusive, empty when `start >= end`).
- `(acc type)` declares the accumulator; `type` may be any scalar type
  (`u32`, `i64`, `f64`, `bool`, `str`). `init_expr` must have that type.
- `step_expr` must have the accumulator type; on each iteration its value becomes the
  next accumulator. The loop expression itself has the accumulator type.
- `(max_steps N)` requires `N` to be an integer literal in `1..=100000`; any other value
  (zero, negative, float, variable, out of range) is `E_LOOP_BOUND`.
- `i` and `acc` are in scope only inside `step_expr`. They are unbound in `start`,
  `end`, and `init_expr` (`E_UNBOUND`).
- Loop variable names share the function-wide binding namespace with parameters and
  `let` bindings and with each other; duplicates are `E_DUPLICATE_BINDING`, reserved or
  Rust-keyword names are `E_RESERVED_IDENT`.
- `loop_bounded` is forbidden inside `pre`/`post` (`E_LOOP_IN_CONTRACT`).

### Step purity and DoS prevention

`step_expr` is pure with respect to the outside world and bounded in call depth:

- `(ret ...)` is forbidden in `step_expr` (`E_LOOP_BODY`).
- Direct filesystem forms (`read-file`, `file-exists`, `write-file`, `append-file`) are
  forbidden in `step_expr` (`E_CAP_DENIED`).
- Calls to any function with `cap != none` are forbidden in `step_expr`
  (`E_CAP_DENIED`).
- Nested `loop_bounded` is forbidden (`E_LOOP_BOUND`), including loops nested inside
  loop components.
- Calls to functions that directly or transitively contain a `loop_bounded` are
  forbidden in `step_expr` (`E_LOOP_BOUND`), computed as a fixed point over the module
  call graph.

Together with `N <= 100000`, these restrictions prevent multiplicative iteration
blowups such as nesting `100000` inside `100000`. Sequential loops and top-level calls
to functions that contain loops remain allowed. Note that a loop step may call a pure
loop-free helper (`cap none`) as long as none of its transitive callees contain loops.

### Runtime guard

The static `max_steps` is enforced at runtime as well: before iterating, generated Rust
computes the number of iterations using `checked_sub` on the widened integer
difference and asserts it is `<= N`; failure panics with `Loop bound exceeded`. Thus a
range such as `0..1000000` is rejected safely before any iteration even though the
compiler cannot always know `end - start` statically.

## 4. Generated Rust

- First line remains `#![forbid(unsafe_code)]`; output is deterministic.
- A call emits `fn_name(arg1, arg2)`.
- A loop emits a block evaluating start/end/init once, then a mutable accumulator
  binding, a `checked_sub` span guard and `assert!(span <= Ni128, "Loop bound exceeded")`,
  then `for i in start..end { acc = step; }` and finally `acc`.
- Compiler-generated temporaries use reserved `__prism_*` names tagged with the
  `max_steps` source line/column, so they cannot collide with user identifiers or other
  loops.
- Pure modules (including modules using only `(cap none)` calls and loops) contain no
  `std::fs`; v0.2 sandbox helpers are still emitted only when a filesystem form is used.

## 5. Diagnostics Additions

| Code | Meaning |
|---|---|
| `E_UNKNOWN_FN` | Call names a function not defined in this module |
| `E_CALL_ARITY` | Wrong number of call arguments |
| `E_CALL_IN_CONTRACT` | `call` used inside `pre` or `post` |
| `E_RECURSION` | Direct, mutual, or longer call cycle |
| `E_LOOP_BOUND` | Invalid `max_steps`, nested loop, or loop-in-step call |
| `E_LOOP_BODY` | `ret` used inside `step_expr` |
| `E_LOOP_IN_CONTRACT` | `loop_bounded` used inside `pre` or `post` |
| `E_TYPE` | Call argument / loop component type mismatch |
| `E_CAP_DENIED` | Capability too weak for a call, or I/O/impure call in `step_expr` |

Existing codes `E_DUPLICATE_BINDING`, `E_UNBOUND`, `E_RESERVED_IDENT`, `E_LITERAL`, and
`E_EXAMPLE` keep their v0.1/v0.2 meanings. All diagnostics keep the JSON shape and
`(line, col, code)` ordering.

## 6. GBNF Export

`prism emit-gbnf` includes `call`, `loop_bounded`, `loop-index`, `loop-acc`, `loop-max`,
`loop-index-type`, and `loop-bound` rules. `loop-bound` matches `1`–`99999` with no
leading zero, or `100000`.

## 7. Fixtures and Verification

- Valid fixtures: `fixtures\valid\call_composition.prism` (forward/nested calls, pure
  helper called from loop step) and `fixtures\valid\loop_accumulators.prism` (f64/i64/u32
  accumulators, empty ranges, conditional step).
- Invalid fixtures cover every new diagnostic: `call_unknown`, `call_arity`, `call_type`,
  `call_recursion`, `call_cap_denied`, `call_in_contract`, `loop_in_contract`,
  `loop_bound`, `loop_step_ret`, `loop_step_io`, `loop_step_call_impure`, `loop_nested`,
  `loop_step_call_loop`, `loop_step_scope`, `loop_type_mismatch`,
  `loop_duplicate_binding`, `loop_step_type`.
- `tests\v03_compiler.rs` compiles and runs generated Rust with
  `rustc --edition 2021 --test -D warnings` and checks the runtime guard panics with
  `Loop bound exceeded`.
- `tests\v03_diagnostics.rs` checks call resolution, recursion, capabilities, contracts,
  loop bounds, types, scopes, duplicate bindings, step purity, nesting, and transitive
  loop calls.
- `scripts\verify.ps1` builds and runs `call_composition.prism`, checks generated safety
  and guard text, and validates the expected error code of every v0.3 invalid fixture.

## 8. Out of Scope

Cross-module libraries/imports/exports, recursion or tail calls, owned strings, unbounded
loops, nested loops, and general mutation remain future work.
