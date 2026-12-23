# Prism-IR v0.4 (LEL libraries + calls + bounded loops)

Prism-IR (`prism`) is a small, deterministic intermediate language written as S-expressions
and compiled to safe Rust (`#![forbid(unsafe_code)]`). Each function carries a capability
declaration, runtime preconditions and postconditions, and embedded example tests that
become Rust `#[test]` functions.

The compiler uses only the Rust standard library: zero external crates, no `unsafe`, no
networking, and no process spawning. Pure functions keep `(cap none)`; v0.2 adds
`(cap fs_read)` / `(cap fs_write)` with sandboxed file operations; v0.3 adds
intra-module `(call ...)` and bounded `(loop_bounded ...)`; **v0.4 adds the Library
Embedding Layer (LEL)**: `(lib ...)` / `(use ...)`, isolated Rust library modules,
acyclic cross-module call graphs, cross-module capability and loop-purity checks,
`prism catalog`, a manifest schema `1.1` with library SHA-256 hashes, and `stdlib/`.

## Requirements

- Rust stable (edition 2021) with `cargo`, `rustc`, `rustfmt`, and `clippy`
- PowerShell 5.1+ to run the verification harness

## Downloads

Prebuilt Windows x64 binaries and checksums are attached to
[GitHub Releases](https://github.com/CamoDyr/Prism-IR/releases).

On Windows you can simply double-click `prism.exe`: it opens an interactive menu
to check a `.prism` file, build it into Rust, try a built-in example, or show the
GBNF grammar. You can also drag a `.prism` file onto `prism.exe` to check it. The
interactive mode waits for Enter before closing, so the window stays open.

## Quick Start

```powershell
cargo build
New-Item -ItemType Directory -Force target\smoke | Out-Null
.\target\debug\prism.exe check examples\accuracy.prism
.\target\debug\prism.exe build examples\accuracy.prism -o target\smoke\accuracy.rs
rustc --edition 2021 --test -D warnings target\smoke\accuracy.rs -o target\smoke\accuracy_tests.exe
.\target\smoke\accuracy_tests.exe
```

### v0.4 LEL example

```lisp
(use "finance" (tax_total) (round_bps as round_alias))

(fn total_with_tax ((amount i64) (rate_bps i64)) -> i64
  (cap none)
  (pre (and (>= amount 0) (and (>= rate_bps 0) (<= rate_bps 10000))))
  (post (>= result amount))
  (example (amount 1000) (rate_bps 825) => 1082)
  (call tax_total amount rate_bps))
```

```powershell
.\target\debug\prism.exe catalog --lib-dir stdlib --compact
.\target\debug\prism.exe check fixtures\v04\lel_ok.prism --lib-dir stdlib
.\target\debug\prism.exe build fixtures\v04\lel_ok.prism -o target\smoke\lel_ok.rs --lib-dir stdlib
rustc --edition 2021 --test -D warnings target\smoke\lel_ok.rs -o target\smoke\lel_ok_tests.exe
.\target\smoke\lel_ok_tests.exe
```

The generated Rust file contains `mod math`, `mod finance`, `mod visual` (as needed) and
the main module, with library examples tested inside each module.

## CLI

| Command | Purpose |
|---|---|
| `prism check <file.prism> [--lib-dir <dir>]` | Validate a module and imports; prints `{"status":"ok","functions":N}` or error JSON (exit 1) |
| `prism build <file.prism> -o <out.rs> [--lib-dir <dir>]` | Emit `<out.rs>` and `<out.rs>.manifest.json` (schema 1.1) |
| `prism catalog --lib-dir <dir> [--compact]` | Print token-efficient exported library signatures for LLM prompts |
| `prism emit-gbnf` | Print the static GBNF grammar including `lib`/`export`/`use`/`as` |

Exit codes: `0` success, `1` input program/library/source error, `2` CLI usage or
output-write error. Diagnostics are one JSON object sorted by `(line, col, code)` with
`code`, `node`, `line`, `col`, `message`, and `hint`.

## Language at a Glance

- Types: `u32`, `i64`, `f64`, `bool`, `str` (`&'static str` in Rust).
- Top-level forms: `(lib <name> (export ...))`, `(use "<lib>" (fn) (fn as alias))`, `(fn ...)`.
- Function clauses: one `(cap none|fs_read|fs_write)`, one or more `pre`, `post`, `example`.
- Expressions: literals, identifiers, `let`, `if`, `ret`, arithmetic/comparisons, `and`/`or`/`not`,
  `to-f64`, sandboxed `read-file`/`write-file`/`append-file`/`file-exists`, `call`, `loop_bounded`.
- LEL security: `--lib-dir` is canonicalized; library names are simple identifiers;
  `..`/path separators/escaping symlinks are rejected (`E_IMPORT`/`E_LIB_IO`); import cycles
  are `E_CALL_CYCLE`; capability and loop-purity rules propagate across libraries.
- Built-in `stdlib/`: `math.prism`, `finance.prism`, `visual.prism` (verified with examples).

## Built-in stdlib

- `stdlib/math.prism`: `clamp_i64`, `min_i64`, `max_i64`, `abs_i64`, `ratio_scale`, `percent_i64`.
- `stdlib/finance.prism`: `safe_rate_bps`, `bps_of`, `add_bps`, `round_div`, `round_bps`,
  `tax_total` (imports `math`).
- `stdlib/visual.prism`: `progress_pct`, `bar_units`, `bar_fill`, `bar_level`, `status_label`,
  `bar_pattern`, `report_write` (sandboxed ASCII progress/report helpers, `cap fs_write`).

## Manifest

`schema_version` is `"1.1"`, `compiler_version` is `"0.4.0"`; fields include
`source_sha256`, `rust_sha256`, `libraries` (`name`, `file`, `sha256`), `functions`, and
`test_count`. SHA-256 is implemented in-crate without external dependencies.

## Models

Public GGUF models for Prism-IR generation are available on Hugging Face:

| Model | Main files | Status |
|---|---|---|
| [CamoDyr/Prism-Spectrum-Alpha-3B-GGUF](https://huggingface.co/CamoDyr/Prism-Spectrum-Alpha-3B-GGUF) | `prism-spectrum-alpha-3b-q8_0.gguf` (Q8_0, ~3.62 GB), `prism_v0.2.gbnf`, `prism-chat-template.jinja` | Qwen2.5-Coder-3B + Prism-IR v0.2 QLoRA adapter v12; narrow compiler-gated fallback for v0.2 |
| [CamoDyr/Prism-Spectrum-Lambda-7B-GGUF](https://huggingface.co/CamoDyr/Prism-Spectrum-Lambda-7B-GGUF) | `Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf` plus standalone F16 GGUF-LoRA adapters `prism-qwen7b-v3-lora-f16.gguf` (v0.2) and `prism-qwen7b-v6.1-lora-f16.gguf` (experimental v0.4-lel), GBNF grammars, chat templates, launchers | v3 works inside the compiler + tests + repair loop; v6.1 is experimental and not release-quality |

The models are narrow generators for Prism-IR modules, not general chat models. See each
model card for quantisation notes, benchmarks, limitations, and `llama.cpp` launch commands.

## Repository Layout

- `src\` — compiler modules (each `.rs` file at most 300 lines, zero external crates)
- `stdlib\` — built-in Prism-IR libraries (`math`, `finance`, `visual`)
- `tests\` — integration tests (compiler, diagnostics, CLI, v0.2 fs, v0.3, v0.4 LEL)
- `examples\` — smoke examples; `fixtures\` — valid/invalid/v0.4 fixture suites
- `docs\` — normative specs (`SPEC_v0.1.md`..`SPEC_v0.4.md`), guides (`SKILL.*.md`),
  implementation plan (`IMPLEMENTATION_PLAN.md`), GBNF grammar, and chat template
- `scripts\verify.ps1` — closed-loop verification harness

## Verification

```powershell
powershell -ExecutionPolicy Bypass -File scripts\verify.ps1
```

The harness checks formatting, clippy, tests, zero dependencies, 300-line budget, smoke
build, generated Rust safety and `rustc --test`, v0.2 sandbox actions, v0.3 composition
and diagnostics, v0.4 LEL build/run/catalog/diagnostics/stdlib, manifest 1.1 hashes, GBNF
export, and documentation budgets.
