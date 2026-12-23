# Prism-IR v0.2 — Filesystem Capabilities and Sandbox

Status: normative addendum to `docs/SPEC_v0.1.md` for branch `v0.2-full`.
Everything in v0.1 remains valid except capability handling and the new forms below.
The compiler version is `0.2.0`; the manifest `schema_version` remains `"1.0"`.

## 1. Capabilities

Every function still declares exactly one `(cap <name>)` clause.

| Capability | Meaning |
|---|---|
| `none` | Pure value function; default-deny for all I/O. |
| `fs_read` | May use `read-file` and `file-exists` inside `./sandbox`. |
| `fs_write` | May use `read-file`, `file-exists`, `write-file`, and `append-file` inside `./sandbox`. |

Any other capability name is `E_CAP_UNKNOWN` (`E_CAP_UNSUPPORTED` is no longer emitted).
Using an I/O form without a sufficient capability is `E_CAP_DENIED`.

Contracts `pre` and `post` are always checked with an implicit `(cap none)` context: they may
not call I/O forms. Only the function body receives the declared capability.

## 2. New expression forms

| Form | Inputs | Result | Required capability |
|---|---|---|---|
| `(read-file path)` | `path: str` | `str` | `fs_read` or `fs_write` |
| `(file-exists path)` | `path: str` | `bool` | `fs_read` or `fs_write` |
| `(write-file path content)` | `path: str`, `content: str` | `bool` | `fs_write` |
| `(append-file path content)` | `path: str`, `content: str` | `bool` | `fs_write` |

`write-file` creates parent directories under `./sandbox` as needed and returns `true` when
the write succeeds, `false` on an I/O error or a rejected path. `append-file` creates the file if
absent and appends UTF-8 bytes, with the same boolean result convention. `read-file` reads a UTF-8
file and returns its contents as `str`; missing or unreadable files and rejected paths return an
empty string `""` without panicking. `file-exists` returns `true` only for a regular file inside
the sandbox and `false` for missing or rejected paths.

`str` remains `&'static str` in generated Rust; the runtime helper leaks the read buffer via
`Box::leak` because v0.2 has no owned-string type and no loops. This is safe Rust and requires
no `unsafe`.

## 3. Sandbox contract

The runtime root is `<current working directory>/sandbox`, created on demand.

- Paths are relative, `/`-separated, and must contain only non-empty normal components.
- Absolute paths, drive prefixes, `..`, `.`, empty paths, and backslash characters are
  rejected at runtime without performing I/O and without panicking: `write-file` and
  `append-file` return `false`, `file-exists` returns `false`, and `read-file` returns `""`.
- The nearest existing ancestor (or the target itself) is canonicalized; if it resolves
  outside the canonical sandbox root, the operation is rejected with the same non-panicking
  results (`false` / `false` / `""`).
- Only files strictly below the sandbox root can be read, written, appended, or tested.

## 4. Generated Rust

- First line remains `#![forbid(unsafe_code)]`.
- Pure modules (`cap none` only, no I/O forms) emit no filesystem helpers and contain no
  `std::fs`, so the v0.1 pure-code safety contract is unchanged.
- Modules emit only the runtime helpers needed for the I/O forms they use:
  `prism_sandbox_root` and `prism_sandbox_path` when any I/O form is used, plus the matching
  subset of `prism_read_file`, `prism_write_file`, `prism_append_file`, and `prism_file_exists`
  (for a program the set is the union across the main module and LEL libraries). Helpers are not
  marked `#[allow(dead_code)]`, contain no `expect`/`panic!`, and report sandbox failures through
  `Result`, `false`, or `""`. They use only safe `std::fs`, `std::io`, `std::path`, and
  `Box::leak`; there is no `unsafe`, process, or network API.
- Expressions map to `prism_read_file(arg)`, `prism_file_exists(arg)`,
  `prism_write_file(path, content)`, and `prism_append_file(path, content)`.

## 5. Tests and manifest

- The `example` clause remains mandatory for every function. Generated tests execute I/O
  inside `./sandbox`, so examples that read files require the fixture to exist in
  `./sandbox` when the generated Rust tests run. Write examples create/overwrite their files.
- Manifest `compiler_version` is `"0.2.0"`; `capability` reports `none`, `fs_read`, or
  `fs_write`; other fields and SHA-256 rules are unchanged.

## 6. Diagnostics additions

| Code | When |
|---|---|
| `E_CAP_DENIED` | I/O form used with insufficient capability or inside a contract. |

Allowed capability list in `E_CAP_UNKNOWN` hints is `none`, `fs_read`, `fs_write`.

## 7. Verification

`scripts\verify.ps1` additionally builds `fixtures\valid\fs_write_actions.prism` and
`fixtures\valid\fs_read_actions.prism`, compiles them with `rustc --test -D warnings`, runs
their tests against `sandbox\` fixtures, and checks that generated I/O code contains no
`unsafe`, `std::process`, `std::net`, `.expect(`, or `panic!`. Rust integration tests in
`tests\v02_fs.rs` cover capability denial, pure-vs-I/O code generation, granular helper emission,
successful sandbox actions, and non-panicking runtime rejection of a `..` escape (`false` / `""`).

## 8. Explicitly out of scope for v0.2

Bounded loops (`loop_bounded`), function calls, owned strings, network/process capabilities,
and the v0.3 library embedding layer remain future work.
