# Prism-IR v0.9.0 — Normative Language and Toolchain Specification

This document is the cumulative normative specification for **Prism-IR v0.9.0
Pre-Release**. It consolidates `SPEC_v0.1.md` (core language), `SPEC_v0.2.md`
(filesystem capabilities and sandbox), `SPEC_v0.3.md` (calls and bounded loops),
`SPEC_v0.4.md` / `SPEC_v0.4.1.md` (LEL modules, catalog, checked arithmetic) and
`SPEC_v0.6.md` (explain/audit, fuel/depth, Python backend), and adds the
v0.7–v0.9.0 hardening: Poka-Yoke guards, strict implicit taint, backup/undo and
the `prism_exec_tool` allowlist and the persistent `prism shell` / `prism_shell_step` session.
Where an older document differs, this document wins.

Compiler version string: `0.4.1` (language/manifest compatibility identifier, kept
unchanged for manifest schema `1.1`); product/release version: **v0.9.0**;
manifest schema: `1.1`; zero external crates; generated Rust starts with
`#![forbid(unsafe_code)]`; every `src/*.rs` file is ≤ 300 lines.

## 1. Lexical structure and surface syntax

- Source is UTF-8; line comments start with `;`. Nesting depth is limited to 128
  (`E_DEPTH`).
- Atoms: integers (`u32`/`i64`), floats (`f64`), booleans `true`/`false`, strings
  (`"..."` with standard escapes), identifiers `[A-Za-z_][A-Za-z0-9_]*`.
- Types: `u32`, `i64`, `f64`, `bool`, `str`. In generated Rust, `str` is `std::borrow::Cow<'static, str>`: string literals are borrowed `&'static str` values (`Cow::Borrowed`), while dynamic runtime strings (such as `read-file` results) are owned `String` values (`Cow::Owned`) managed without `Box::leak`.
- A module is a sequence of top-level forms:
  - `(lib <name> (export <fn> ...))` — at most once; declares an importable library;
  - `(use "<lib>" (<fn> [as <alias>]) ...)` — imports exported functions of a library;
  - `(fn <name> ((<param> <type>) ...) -> <type> <clause>...)` — a function.
- Function clauses, in order: one `(cap none|fs_read|fs_write)`, one or more
  `(pre <bool-expr>)`, one or more `(post <bool-expr>)`, one or more
  `(example (<param> <literal>) ... => <literal>)`, then exactly one body expression.
- Expressions: literals, identifiers, `(let ((<name> <type> <expr>) ...) <body>)`,
  `(if <cond> <then> <else>)`, `(ret <expr>)`, arithmetic `+ - * /`, comparisons
  `== != < <= > >=`, boolean `and or not`, `(to-f64 <expr>)`,
  sandboxed I/O `(read-file <path>)`, `(write-file <path> <content>)`,
  `(append-file <path> <content>)`, `(file-exists <path>)`, `(call <fn> <args>...)`
  and `(loop_bounded <max_steps> ...)` with `loop-index`, `loop-acc`, `loop-max`,
  `loop-step`/`step_expr` rules from `SPEC_v0.3.md`.
- Capabilities form the lattice `none < fs_read < fs_write`. A function may use only
  I/O covered by its declared `(cap ...)` (`E_CAP_DENIED`). Contracts and examples are
  validated statically; `pre`/`post` must be `bool` (`E_CONTRACT_TYPE`).

## 2. LEL modules (`(lib ...)`, `(use ...)`)

- `(lib <name> (export fn1 fn2 ...))`: `<name>` is an identifier (not reserved);
  exports are unique, non-empty and must name functions defined in that file.
- `(use "<lib>" (fn1) (fn2 as alias) ...)`: legal only at top level and requires
  `--lib-dir <dir>` (`E_LIB_IO` if missing). Every imported name must be exported by
  `<lib>` (`E_IMPORT`); aliases default to the function name and must be unique and
  must not collide with local functions. Imported functions are called by alias:
  `(call alias arg...)`.
- Resolution and path security: `--lib-dir` is canonicalized; the requested file is
  `<lib-dir>/<name>.prism`. Library names containing path separators, `..`, `:`, `.`
  or punctuation are rejected with `E_IMPORT`; escaping symlinks are `E_IMPORT`;
  missing/unreadable/non-UTF-8 files are `E_LIB_IO`. Symlinks resolving inside
  `--lib-dir` are allowed.
- Call graphs: local recursion (direct or mutual) is `E_RECURSION`; library import
  cycles (`a -> b -> ... -> a`, including self-import) are `E_CALL_CYCLE`.
  Cross-module calls are allowed only through declared imports.
- Capability and loop-purity rules propagate across library boundaries: a caller's
  capability must cover every callee's declared capability (`E_CAP_DENIED`), and
  `loop_bounded` step restrictions also apply to imported callees (`E_LOOP_BOUND`,
  `E_LOOP_BODY`, `E_CAP_DENIED`).
- Code generation: each imported library becomes an isolated Rust module in
  alphabetical order (`mod <lib> { pub fn ...; #[cfg(test)] mod tests { ... } }`);
  aliased calls are rewritten to `crate::<lib>::<function>(...)`. Library examples
  become tests inside that module. Filesystem helpers are emitted once at crate root.
- Catalog: `prism catalog --lib-dir <dir> [--compact]` scans direct `*.prism` files,
  requires a valid `(lib ...)` declaration and emits deterministic, sorted exported
  signatures. Default format is one block per library:
  `fn clamp_i64(x: i64, lo: i64, hi: i64) -> i64 | cap none | pre 1 post 1 examples 3`.
  `--compact` emits one line per library:
  `math: clamp_i64(i64,i64,i64)->i64[none], ...`.
- Built-in `stdlib/`: `math.prism` (`clamp_i64`, `min_i64`, `max_i64`, `abs_i64`,
  `ratio_scale`, `percent_i64`), `finance.prism` (basis-point and tax helpers,
  imports `math`), `visual.prism` (ASCII progress/status helpers and
  `report_write` with `cap fs_write`).

## 3. Checked integer arithmetic

- Integer `+ - * /` on `u32` and `i64` are checked in both backends. Overflow,
  division by zero and `i64::MIN / -1` are deterministic runtime failures:
  Rust panics with a message starting `Prism-IR add|sub|mul|div failure`; Python
  raises `RuntimeError("Prism-IR <op> failure (...)")`. No wrap-around occurs in
  any build profile.
- `f64` keeps IEEE-754 semantics (including `inf`/`NaN` on division by zero).
- Loop bounds use an `i128` `checked_sub` span guard and require a static
  `max_steps` in `1..=100000`; loops cannot be nested and step expressions cannot
  contain `ret`, direct I/O, impure calls or loop-bearing calls (`E_LOOP_BOUND`,
  `E_LOOP_BODY`, `E_CAP_DENIED`).

## 4. Deterministic verification report (`prism explain`, `prism audit --trace`)

```text
prism explain <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force]
prism audit --trace <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force]
```

Default output is Markdown; `--format json` / `--json` emits deterministic JSON
(schema `prism.explain/1`, sorted diagnostics, LF newlines, no timestamps). The report
contains: requested vs actual capabilities per module/function; contract classification
`STATIC_PROVEN` or `RUNTIME_CHECKED` (runtime asserts remain in generated Rust); the
trace of all 22 safety rules `R01..R22` with category/status/evidence; resource bounds
(`fuel: &mut u64`, `fuel_default = 100000`, `max_call_depth = 64`,
`fs_max_file_bytes = 1048576`, `fs_max_total_write_bytes = 5242880`, taint rule);
and SHA-256 hashes of source, generated Rust and manifest. On compilation error the
report is deterministic (`status: error`, rules `blocked`) and exits with code 1.

The 22 rules are: R01 lexical integrity; R02 grammar/S-expression validity; R03
clause structure; R04 parentheses/depth ≤ 128; R05 identifier hygiene; R06 scoping;
R07 bidirectional typing/literals; R08 operator typing and checked integers; R09
if/ret/Never unification; R10 contract typing and purity; R11 example/test emission;
R12 capability declaration; R13 capability lattice; R14 loop purity/bounds; R15
acyclic local calls; R16 cross-module import isolation; R17 safe Rust emission;
R18 I/O taint and sandbox quotas; R19 fuel/depth guards; R20 deterministic
diagnostics and manifest hashes; R21 zero crates/std-only/line budget; R22 complete
deterministic output.

## 5. Fuel and call-depth limits

- Generated Rust user functions take `fuel: &mut u64`; example tests start each
  chain with `PRISM_DEFAULT_FUEL = 100_000`. Every function entry charges 1 fuel;
  every `loop_bounded` charges 1 at entry and 1 per iteration before evaluating the
  step expression. Exhaustion panics deterministically with
  `Prism-IR fuel exhausted at <site>`.
- Call depth is bounded by `PRISM_MAX_CALL_DEPTH = 64` via a safe RAII thread-local
  guard (`PrismCallGuard`); exceeding it panics with
  `Prism-IR call depth exceeded (max_call_depth = 64)`. Static recursion rejection
  remains in force as an independent check.
- The Python backend mirrors both limits with `fuel: list[int]` and
  `_PrismCallGuard`, raising `RuntimeError` with equivalent messages.

## 6. Sandbox memory limits and I/O taint

- Generated Rust/Python tests resolve relative paths under `./sandbox`; absolute
  paths, `..` and escaping symlinks/reparse points are rejected at runtime.
- Single-file cap: `1_048_576` bytes (1 MiB) for `write-file`, `append-file`
  (existing size + appended bytes) and `read-file` (oversized read returns `""`).
  Total write budget: `5_242_880` bytes (5 MiB) per execution process/thread;
  exceeding calls return `false` without writing. Failures are panic-free.
- `E_TAINT_PATH`: data returned by `read-file` may never flow into a path argument
  of `read-file`, `file-exists`, `write-file` or `append-file` (directly, through
  `let`, branches, calls, parameters or library functions).
- `E_TAINT_IMPLICIT` (RT30, strict implicit taint): `write-file` and `append-file`
  are rejected inside either branch of an `if` whose condition depends on
  `read-file` taint, even when the written path/content itself is not tainted.
  Reading external data as file *content* remains allowed.
- On Unix, generated Rust `read-file` and `file-exists` reject hardlinked files inside
  `./sandbox` via `std::os::unix::fs::MetadataExt::nlink(&meta) > 1` (D1 closed on Unix,
  symmetric with Python). On Windows `std::os::windows::fs::MetadataExt::number_of_links`
  remains unstable in `std`, so safe-std generated Rust `read-file`/`file-exists` follow a
  hardlink inside `./sandbox` (the remaining D1 residual). Generated Rust
  `write-file`/`append-file` use atomic temp+rename so an outside hardlink target cannot be
  overwritten; Python rejects `st_nlink > 1` for all file operations.

## 7. Python backend

`prism build <file.prism> -o <out.py> --target python [--lib-dir <dir>]` emits a
single self-contained Python 3 file using only the standard library (`math`,
`pathlib`, `unittest`). Manifest schema stays `1.1`, with the generated output hash
in `rust_sha256` and library SHA-256 entries. The Python backend preserves checked
arithmetic, contracts (including postconditions after early `ret`), fuel/depth,
sandbox path/quotas/taint, LEL module translation and `(example ...)` →
`unittest` tests (`python out.py` or `python -m unittest`).

## 8. Poka-Yoke guards, backups and undo

- **Sandbox startup guard:** global `--sandbox <dir>` on `prism` and `prism-mcp`
  (`--sandbox <dir>`, default cwd) validates the directory before any work. Drive or
  filesystem roots, system directories, `$HOME` itself, directories containing
  `.env`, `.env.*`, `.ssh` or `*.pem`, UNC/device paths and symlink/junction/reparse
  roots are rejected with `E_SANDBOX` (exit 2).
- **Protected outputs (`E_PROTECTED_PATH`):** compiler/eval outputs may not overwrite
  `.git/`, `.ssh`, `Cargo.toml`, `package.json`, `.env*`, `*.pem`,
  `prism-tools.json` without explicit `--force` (protected project files), and may
  never target UNC/device paths, drive-relative/root-relative paths, Windows lexical
  aliases (trailing dot/space, ADS `:$DATA`, 8.3 short names), symlinks/junctions or
  hardlinked files (link count > 1). Output paths must resolve inside the project
  directory. Outputs are written atomically (staged temp files, validated together).
- **Snapshots and `prism undo`:** successful compiler outputs create a snapshot in
  `.prism_backup/run-XXXXXXXX/` (last 10 runs kept) storing original contents and
  strict metadata. `prism undo` runs a full preflight before touching any target,
  validates metadata, stays inside the project, refuses protected/aliased/linked
  targets and rolls back staging on failure; errors are `E_BACKUP` or `E_UNDO`.
- **External tool allowlist (`prism_exec_tool`, v0.8):** disabled by default
  (`E_TOOL_DENIED`) unless `prism-mcp --tools-config <prism-tools.json>` is given;
  config must live outside the sandbox (`E_PROTECTED_PATH`); hard stop-list
  (`rm`, `del`, `rmdir`, `format`, `sh`, `bash`, `cmd`, `powershell`, `pwsh`,
  `curl`, `wget`) and malformed configs are `E_UNSAFE_TOOL_CONFIG` (exit 2).
  Arguments with shell metacharacters, `..`, absolute paths, unknown flags or
  `prism-tools.json` targets are rejected. Execution is direct `Command::new`
  (no shell), `current_dir` is the verified sandbox, environment is cleared with only
  minimal base variables (`PATH`, `SYSTEMROOT`, `COMSPEC`, `TEMP`, `TMP` on Windows, plus
  `SYSTEMDRIVE` for `rustc`; `PATH`, `HOME`, `TMPDIR`, `LANG` on Unix); default timeout
  15 s (max 60 s via config), per-stream 64 KB output cap with `truncated: true`, timeout
  → `E_TOOL_TIMEOUT`.
  **Round 7 — RT13 closed by default:** `require_os_sandbox` defaults to `true`; on Unix the tool is
  auto-wrapped with `bwrap --unshare-all --die-with-parent --new-session` when available,
  otherwise `E_UNSAFE_TOOL_CONFIG`; on Windows an explicit `sandbox_wrapper` argv array is
  required, otherwise `E_UNSAFE_TOOL_CONFIG`; explicit `"require_os_sandbox": false` is an
  administrator opt-out.
- **Persistent shell session (`prism shell`, `prism_shell_step`):** `ShellSession` tracks
  `session_id`, verified sandbox root + `FileId` (re-verified before every step), `fuel_left`
  (default `500_000`), `total_written` (session cap `5 MiB`), `tainted`, `strict_taint`
  (default `true`) and per-file snapshots for `undo-session`. Steps: `(step (read-file
  "<path>"))`, `(step (write-file "<path>" "<content>"))`, `(step (append-file "<path>"
  "<content>"))`, `(step (exec "<tool>" "<arg>" ...))`, `(step (run-ir "<prism_code>"))`,
  `(step (status))`, `(step (reset-taint))`, `(step (undo-session))`. Every step returns
  deterministic JSON `{"status":"ok"|"error","code":...,"tainted":...,"fuel_left":...,
  "output":...}`. Fuel costs: `read-file`/`write-file`/`append-file` 100, `exec` 1,000,
  `run-ir` 2,000; exhaustion is `E_FUEL_EXHAUSTED`. `read-file`, `exec` and `run-ir` set
  `tainted = true`; with `strict_taint = true`, `write-file`, `append-file` and `exec`
  return `E_SESSION_TAINT` until `(step (reset-taint))` (CLI opt-out `--no-strict-taint`).
  `ShellSession.allow_model_reset_taint` is `true` by default for the human CLI `prism shell`
  but `false` by default for MCP `prism-mcp` (`--allow-model-reset-taint` is the explicit
  host opt-in); when false, `(step (reset-taint))` returns `E_TAINT_RESET_DENIED` and leaves
  `tainted = true` (Host vs. Model trust boundary).
  Paths are sandbox-relative; traversal/absolute/backslash/colon/reparse paths return
  `E_SANDBOX`; protected files return `E_PROTECTED_PATH`; writes are limited to 1 MiB/file
  and 5 MiB/session (`E_WRITE_QUOTA`), use atomic temp+rename, reject hardlinks on every
  platform via the file-identity link count (`E_SANDBOX`), canonicalize existing paths
  before the protected check (blocking Windows 8.3 aliases), and are snapshotted for
  transactional `(step (undo-session))` rollback with preflight + mid-apply rollback
  (`E_UNDO`). Parser whitespace is ASCII `[ \t\r\n]` only; GBNF string rules exclude raw
  control characters (`\x00-\x1f`); invalid UTF-8 step lines return `E_STEP_SYNTAX` JSON
  and the session continues. `exec` reuses the `exec_guard` allowlist + OS sandbox +
  `env_clear()` policy (Section 8).

## 9. MCP server

`prism-mcp` is a std-only newline-delimited JSON-RPC 2.0 server over stdio
(`initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`).
JSON depth is limited to 256 (`-32700`), invalid UTF-8/JSON-RPC errors use standard
codes, and CLI args are UTF-8 validated. Tools: `prism_run(code, target="python"|"rust",
lib_dir="stdlib")` runs `check → explain → compile → sandboxed tests` (default Python;
in Round 7, `lib_dir` is canonicalized and escapes outside the sandbox/configured library root
are rejected with `E_LIB_IO`;
Rust via `rustc --edition 2021 --test -D warnings`), returns compact diagnostics
(`E_RUSTC`, `E_TEST`, `E_TIMEOUT`), capabilities, contracts, 22 rules and source hash;
`prism_inspect_map(code, format="mermaid"|"json"|"html")` emits call/capability maps;
`prism_exec_tool(tool, args)` runs only whitelisted external tools (Section 8);
`prism_shell_step(step)` executes one `(step (...))` command against the connection's
persistent `ShellSession` (Section 8) and returns the same JSON object in
`structuredContent` (with `isError: true` when `status` is `error`).

### 9.1. `prism shell` CLI and GBNF

`prism [--sandbox <dir>] shell [--lib-dir <dir>] [--tools-config <file>]
[--no-strict-taint] [--no-reset-taint] [--emit-gbnf]` reads one `(step (...))` command per
stdin line and prints one deterministic JSON result per line. `--emit-gbnf` prints the
compact host GBNF grammar (also stored in `docs/prism_shell.gbnf`) restricting output to
valid `(step (...))` forms for the eight commands above; `--emit-gbnf --no-reset-taint`
prints the untrusted model grammar (`docs/prism_shell_untrusted.gbnf`) which omits the
`reset-taint` rule entirely. `prism-mcp` accepts `--allow-model-reset-taint` (default false)
to opt into model-initiated resets; otherwise model steps get `E_TAINT_RESET_DENIED`.

## 10. CLI, manifest and exit codes

```text
prism check <file.prism> [--lib-dir <dir>] [--diag-mode compact|full]
prism build <file.prism> -o <out> [--target rust|python] [--lib-dir <dir>] [--diag-mode compact|full] [--force]
prism explain <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force]
prism audit --trace <file.prism> [--lib-dir <dir>] [--format markdown|json|text] [--json] [--out <path>] [--force]
prism map <file.prism> [--lib-dir <dir>] [--format html|json|mermaid] [--out <path>] [--force]
prism undo
prism catalog --lib-dir <dir> [--compact]
prism emit-gbnf
prism shell [--lib-dir <dir>] [--tools-config <file>] [--no-strict-taint] [--no-reset-taint] [--emit-gbnf]
prism-mcp [--sandbox <dir>] [--lib-dir <dir>] [--tools-config <prism-tools.json>] [--allow-model-reset-taint]
```

Flags may appear in any order; missing/duplicate/unknown options are `E_USAGE`
(exit 2). Success is exit 0; compile/source/library errors are exit 1; output write
and usage/sandbox errors are exit 2. `check` prints `{"status":"ok",...}` or
`{"status":"error","diagnostics":[...]}`; diagnostics are sorted by source position
with `(line, col, code)` and compact/full hint modes.

`<out>.manifest.json` (schema `1.1`) contains `schema_version`, `compiler_version`,
`source_sha256`, `rust_sha256`, sorted `libraries` entries
(`{"name","file","sha256"}`), `functions` metadata and `test_count`. Hashes use the
in-crate SHA-256 implementation.

## 11. Complete error code reference

Compiler/source diagnostics (exit 1 unless noted):

| Code | Meaning |
|---|---|
| `E_LEX` | Invalid token, unterminated string, bad escape or number |
| `E_IDENT` | Malformed identifier atom |
| `E_PAREN` | Unbalanced or unexpected parenthesis |
| `E_SYNTAX` | Malformed form, wrong item count, clause order or top-level form |
| `E_DEPTH` | Nesting depth exceeds 128 |
| `E_UNKNOWN_FORM` | Unknown list form in expression position |
| `E_NO_FUNCTIONS` | Module contains no functions |
| `E_DUPLICATE_FN` | Duplicate function name |
| `E_RESERVED_IDENT` | Reserved word/Rust keyword/invalid library or alias identifier |
| `E_DUPLICATE_BINDING` | Duplicate parameter or `let` binding |
| `E_UNBOUND` | Unknown identifier |
| `E_TYPE` | General type or argument/loop component mismatch |
| `E_LITERAL` | Literal out of range or incompatible with expected type |
| `E_CONTRACT_TYPE` | `pre`/`post` expression is not `bool` |
| `E_EXAMPLE` | Malformed example, parameter mismatch or literal type error |
| `E_EXAMPLE_MISSING` | No `(example ...)` clause |
| `E_PRE_MISSING` | No `(pre ...)` clause |
| `E_POST_MISSING` | No `(post ...)` clause |
| `E_CAP_MISSING` | Missing `(cap ...)` clause |
| `E_CAP_DUPLICATE` | More than one `(cap ...)` clause |
| `E_CAP_UNKNOWN` | Unknown capability name (allowed: `none`, `fs_read`, `fs_write`) |
| `E_CAP_DENIED` | Capability insufficient for I/O or callee; I/O/impure call in loop step |
| `E_UNKNOWN_FN` | Call names an undefined or non-imported function |
| `E_CALL_ARITY` | Wrong number of call arguments |
| `E_CALL_IN_CONTRACT` | `call` used inside `pre` or `post` |
| `E_RECURSION` | Direct, mutual or longer local call cycle |
| `E_CALL_CYCLE` | Cross-module library/import call cycle |
| `E_IMPORT` | Malformed/duplicate/unknown import, alias conflict, unexported function, invalid library name/path traversal, escaping symlink, missing/mismatched `(lib ...)` |
| `E_LIB_IO` | Missing/unreadable library dir/file, invalid UTF-8, `--lib-dir` required or not a directory |
| `E_LOOP_BOUND` | Invalid `max_steps`, nested loop or loop-bearing call in step |
| `E_LOOP_BODY` | `ret` used inside loop step |
| `E_LOOP_IN_CONTRACT` | `loop_bounded` used inside `pre` or `post` |
| `E_TAINT_PATH` | `read-file` taint flows into a file path argument |
| `E_TAINT_IMPLICIT` | `write-file`/`append-file` inside an `if` branch controlled by `read-file` taint (RT30) |
| `E_IO` | Source file read error (exit 1) or output write error (exit 2) |
| `E_IO_WRITE` | Failed to write output file (exit 2) |
| `E_INTERNAL` | Internal compiler invariant violation |
| `E_USAGE` | CLI usage error (exit 2) |

Tooling, sandbox, backup and MCP diagnostics:

| Code | Meaning |
|---|---|
| `E_BACKUP` | Snapshot creation/pruning or backup-root failure |
| `E_PROTECTED_PATH` | Protected output/project file, alias/ADS/hardlink/junction/UNC target, outside-project output, or `prism-tools.json` inside sandbox |
| `E_SANDBOX` | Unsafe sandbox directory or failed `--sandbox` change (exit 2) |
| `E_UNDO` | No snapshot, invalid metadata, unsafe/read-only restore target, or rollback failure (including shell `undo-session` preflight/mid-apply rollback) |
| `E_TOOL_DENIED` | `prism_exec_tool` disabled by default or denied tool/config/arguments |
| `E_UNSAFE_TOOL_CONFIG` | Invalid `prism-tools.json` or stop-listed binary (exit 2) |
| `E_TOOL_TIMEOUT` | Whitelisted external tool exceeded its timeout |
| `E_RUSTC` | MCP `prism_run` Rust compilation (`rustc --test`) failed |
| `E_TEST` | MCP `prism_run` generated example tests failed |
| `E_TIMEOUT` | MCP `prism_run` Python/Rust execution timed out (30 s / 60 s) |
| `E_STEP_SYNTAX` | Malformed `prism shell` `(step (...))` command |
| `E_SESSION_TAINT` | `write-file`/`append-file`/`exec` blocked by strict session taint; host must call `(step (reset-taint))` |
| `E_TAINT_RESET_DENIED` | Model-initiated `(step (reset-taint))` denied by the Host vs. Model trust boundary (MCP default; opt in with `prism-mcp --allow-model-reset-taint`) |
| `E_FUEL_EXHAUSTED` | Persistent shell session fuel exhausted |
| `E_WRITE_QUOTA` | Shell file >1 MiB, session writes >5 MiB, or undo snapshot quota exceeded |
| `E_READ_LIMIT` | Shell `read-file` target exceeds 1 MiB |
| `E_TOOL_EXIT` | Shell `exec` step command returned a non-zero exit code |

Diagnostics are emitted as deterministic JSON
(`{"status":"error","diagnostics":[{"code","node","line","col","message","hint"}]}`)
or as MCP `isError: true` results with the same code and a compact hint.

## 12. Verification requirements

The release is accepted only when `cargo fmt --all -- --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` (170 tests,
including `tests/v09_prism_shell.rs`)
and `scripts/verify.ps1` (22 checks) pass, all `src/*.rs` files are ≤ 300 lines,
`Cargo.toml` has zero external dependencies, and generated Rust compiles with
`-D warnings` and `#![forbid(unsafe_code)]`. Eight audit rounds (Rounds 1–6 plus Round 7
OS-sandbox & environment hardening, `tests/v08_round7_hardening.rs`, and Round 8
`prism shell` stress & red-team audit, `tests/v09_prism_shell.rs`) are tracked in
`audit/JUDGE_REPORT_V09.md`; RT13 and RT26 were closed in Round 7
(`require_os_sandbox: true` + `bwrap`/`sandbox_wrapper` + `env_clear()`; canonicalized
`lib_dir`). The only residual documented limitation is D1 on Windows (Rust `read-file`/`file-exists` hardlink behavior; Unix D1 is closed via `std::os::unix::fs::MetadataExt::nlink()`), tracked in `SECURITY.md`.
