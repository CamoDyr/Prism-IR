# ROADMAP: Prism Shell + MCP (master plan)

Status: **master plan v1.0** (2026-12-27), branch `feat/compiler-hardening-v06`,
base `3d8474f` (v0.6 hardening) + `149b034` (VibeMap Native MVP).
Purpose: lock in a single development plan for the local Prism-IR loop:
**Prism Shell** (interactive/batch compiler shell) and **Prism MCP**
(std-only stdio JSON-RPC server for AI agents), built on the v0.6 core.

## 1. Goals and boundaries

### Goals
1. One local entry point for humans and agents: `prism` CLI → `prism shell` → `prism-mcp`.
2. Deterministic "X-ray" verification of every step: `explain`, `audit --trace`,
   `map` (JSON/Markdown/HTML/Mermaid), SHA-256 of artifacts.
3. Safe execution: `#![forbid(unsafe_code)]`, sandbox paths, I/O taint,
   file limits 1 MiB / 5 MiB, fuel 100 000, `max_call_depth = 64`.
4. Zero external dependencies: core and Shell — Rust `std`; MCP — Python stdlib.
5. Backward compatibility of S-expression syntax for 3B/7B/14B models.

### Non-goals (not part of this roadmap)
- Cloud orchestration and billing (separate training/cloud loop).
- Training pipelines and model weights (kept in training/ and HF).
- External Rust crates, network/processes/cryptography in generated code.
- GUI application; VibeMap Native remains a self-contained HTML artifact.

## 2. Architecture

```text
                    +---------------------------+
  human    -------->|  prism shell (Rust std)   |
                    |  commands, session, reports|
                    +-------------+-------------+
                                  | calls the same core functions / CLI
  agent (MCP) ---->+-------------v-------------+
                    | tools/prism-mcp (Python)  |
                    | stdio JSON-RPC 2.0        |
                    +-------------+-------------+
                                  | spawns prism.exe (no shell, timeout)
                    +-------------v-------------+
                    | prism v0.6 core (Rust)    |
                    | check build explain audit |
                    | map catalog emit-gbnf     |
                    +-------------+-------------+
                                  |
              safe Rust (#![forbid(unsafe_code)]) + sandbox + fuel/taint
```

Key principle: **single source of truth — Prism Core**. Shell and MCP do not duplicate
compiler semantics; they call public functions/CLI and pass deterministic
JSON structures (`prism.explain/1`, `prism.map/1`, diagnostics JSON).

## 3. What already exists (P0 — done)

| Component | Status | Artifacts |
|---|---|---|
| Compiler v0.6: explain/audit/22 rules | DONE | `src/explain*.rs`, `src/proof*.rs`, `src/rules.rs`, `docs/SPEC_v0.6.md` |
| Fuel + call depth + sandbox limits + I/O taint + implicit taint | DONE | `src/codegen_runtime.rs`, `codegen_fs_runtime.rs`, `src/taint.rs` (`E_TAINT_PATH`, `E_TAINT_IMPLICIT`) |
| Python backend (`--target python`) | DONE | `src/codegen_python*.rs`, `tests/v06_python_backend.rs`, `training/test_python_backend_replay.py` |
| Poka-Yoke: sandbox guard, backup/undo | DONE | `src/sandbox_guard.rs`, `src/backup.rs`, `src/cli_support.rs` (`prism undo`, `.prism_backup/`) |
| Prism MCP on Rust std (`prism-mcp.exe`) | DONE | `src/mcp_*.rs`, `src/bin/prism_mcp.rs`, `docs/OPENCODE_MCP.md`, `tests/v07_mcp_and_pokayoke.rs` |
| v0.8 `prism_exec_tool` + `exec_guard` (Safe-by-Default whitelist) | DONE | `src/exec_guard.rs`, `src/exec_config.rs`, `src/exec_run.rs`, `src/mcp_exec_tool.rs`, `tests/v08_exec_tool.rs` |
| VibeMap Native MVP (`prism map`) | DONE | `src/vibemap*.rs`, `docs/VIBEMAP.md`, `tests/v06_vibemap.rs` |
| MCP server (Python, legacy tools) | DONE | `tools/prism-mcp/server.py` (kept for compatibility) |
| Checks | PASS | `cargo test --all-targets`, `scripts/verify.ps1` |

## 4. Phases

### Phase 1 — Prism Shell MVP (Rust std, 1–2 iterations)
**Status:** Poka-Yoke foundation is ready (`--sandbox` guard, `E_TAINT_IMPLICIT`,
protected paths, `.prism_backup/` + `prism undo`); interactive `prism shell` remains
the next step.

**Goal:** a reproducible interactive and batch scenario for demo/debugging.

Shell commands (pseudo-repl, `:` prefix; outside Shell — `prism shell [--exec <script>]`):
- `:load <file.prism>` / `:lib-dir <dir>` / `:mode full|compact`;
- `:check` → JSON diagnostics; `:build [-o out.rs]` → Rust + manifest;
- `:explain [--format markdown|json]`; `:audit --trace [--format ...]`;
- `:map [--format html|json|mermaid] [--out path]` (VibeMap Native);
- `:test` → `rustc --test` on generated Rust + run (sandbox cwd);
- `:report [--out path]` → summary Markdown/JSON (check + 22 rules + map);
- `:history`, `:clear`, `:help`, `:quit`; batch mode reads commands from a file/stdio.

Requirements:
- `std` only, no external crates; `src/*.rs` files ≤300 lines;
- stdout — command result only (JSON/Markdown/HTML), logs/hints — to stderr;
- exit codes 0/1/2 matching the CLI; deterministic output; no timestamp/random;
- `:test` runs only in an isolated temporary directory with `sandbox/` inside;
- Windows-friendly UTF-8; drag-and-drop/double-click remains compatible.

Acceptance criteria: `prism shell --exec script` with `check → explain → map → test` gives
PASS on `examples/accuracy.prism`; deterministic output (two runs byte-for-byte);
`cargo fmt/clippy/test` and `verify.ps1` PASS; `prism-v06.exe` rebuilt.

### Phase 2 — Prism MCP v0.8 (stdio JSON-RPC + safe exec whitelist)
**Status: DONE for OpenCode** — native std server `prism-mcp.exe` (`src/mcp_json.rs`,
`src/mcp_exec.rs`, `src/mcp_tools.rs`, `src/mcp_map_tool.rs`, `src/mcp_server.rs`,
`docs/OPENCODE_MCP.md`): `initialize`/`tools/list`/`tools/call` for `prism_run`,
`prism_inspect_map`, and `prism_exec_tool`. v0.8 adds a declarative Safe-by-Default
whitelist `prism-tools.json` (`src/exec_guard.rs`, `src/exec_config.rs`,
`src/exec_run.rs`, `src/mcp_exec_tool.rs`): stop-list (`rm`, `bash`, `powershell`, `curl`, etc.),
sanitized environment, sandbox cwd, 15 s timeout, and 64 KB stdout/stderr cap. Legacy
`tools/prism-mcp/server.py` remains for older clients; further extensions
(resources, batch) are optional.

New/updated tools (new names and schemas — in `tools/prism-mcp/README.md`):
| Tool | Input | Output (structuredContent) |
|---|---|---|
| `prism_check` | `source` or `path`, `lib_dir?`, `diag_mode?` | `{ok, functions, diagnostics[]}` |
| `prism_build` | `source`/`path`, `out_rs?`, `lib_dir?` | `{ok, rust, manifest?, diagnostics[]}` |
| `prism_explain` | `source`/`path`, `lib_dir?`, `format?` | `prism.explain/1` JSON or markdown |
| `prism_audit_trace` | `source`/`path`, `lib_dir?` | `prism.explain/1` JSON (22 rules, contracts, capabilities) |
| `prism_map` | `source`/`path`, `lib_dir?`, `format?: json|mermaid|html` | `prism.map/1` / mermaid / self-contained HTML |
| `prism_catalog` | `lib_dir?`, `compact?` | catalog text |
| `prism_emit_gbnf` | — | GBNF |

Rules: new tool calls follow the existing error contract (`-32602` on
invalid arguments, tool result `isError:true` on compiler errors), timeout ≤600 s,
MCP stdout stays clean (newline-delimited JSON), large HTML/JSON reports
are capped at a reasonable size or returned as `resource_link`/`text` with an explicit limit.
MCP resources (optional): `prism://explain/latest`, `prism://map/latest`.

Acceptance criteria: `python tools/prism-mcp/test_server.py` PASS; smoke calls of all
new tools on `examples/accuracy.prism` and `fixtures/v04/lel_ok.prism --lib-dir stdlib`;
`prism_explain` returns 22 rules; `prism_map --format html` contains no external URLs.

### Phase 3 — VibeMap Native in Shell/MCP
- `:map` in Shell opens/saves HTML and prints the path + SHA-256;
- MCP `prism_map` returns JSON/Mermaid as structuredContent, HTML — as a file artifact
  (without auto-opening a browser in headless mode);
- unified node vocabulary: `id = <module>::<fn>`, edges = deduplicated calls + `count`,
  colors/badges = cap/loop/io; the `prism.map/1` schema contract is frozen.

Acceptance criteria: identical `prism.map/1` from CLI, Shell, and MCP (byte-for-byte);
HTML contains no `<script src=`, `http://`, `https://`, CDN; tests for LEL aliases.

### Phase 4 — Agent loop and verification
- Shell/MCP provide a single scenario `check → explain/audit → repair → build → test`
  with compact diagnostics for the LLM and full diagnostics for humans;
- reports always show: capabilities, static vs runtime contracts, 22 rules,
  fuel/depth/fs limits, taint (`E_TAINT_PATH`);
- model integration: external `llama-server` (not built into the core), strict
  `prism.gbnf`, LoRA GGUF adapters; eval gates Fixed Dev-18 / Holdout v0.5:
  comparison with the 7B c1500 baseline (8/18 off, 7/18 compact, 3/3 adv, 9/26 holdout).

Acceptance criteria: end-to-end smoke `prism shell --exec demo.script` and an MCP session
reproduce the full loop; reports are deterministic; adversarial tests (fuel, depth,
fs limits, taint) PASS.

### Phase 5 — Release and operations
- `docs/SPEC_v0.6.md`, `docs/VIBEMAP.md`, `docs/ROADMAP_PRISM_SHELL_MCP.md`,
  `tools/prism-mcp/README.md` are synchronized;
- `scripts/verify.ps1` is extended with `explain`, `map`, and MCP smoke checks;
- release binary `prism-v06.exe` + reproducible build (`cargo build --release`);
- backward compatibility: S-expression syntax does not change; manifest schema `1.1`.

## 5. Security and quality (invariants)

1. **No `unsafe`** in generated Rust and the core; forbidden: `std::process`, `std::net`
   in generated code; sandbox paths are canonicalized, symlink escape is forbidden.
2. **Resource ceilings:** fuel `100_000` (function entry + loop entry + iteration),
   `max_call_depth = 64`, file ≤1 MiB, total written ≤5 MiB, `read-file` >1 MiB → `""`.
3. **I/O taint:** `read-file` → data is untrusted; using it in paths is forbidden (`E_TAINT_PATH`)
   directly, via `let`, return values, and call arguments (including LEL).
4. **Determinism:** timestamp/random are forbidden in reports; sorting of diagnostics and
   rules is fixed; SHA-256 of source/Rust/manifest.
5. **Secrets:** tokens only in `.env`/external storage, not in repo/logs/chat.
6. **stdout purity:** MCP/Shell stdout — protocol/result only; logs to stderr.
7. **File limit:** `src/**/*.rs` ≤300 lines; zero external crates.

## 6. Phase verification plan

| Phase | Gate commands |
|---|---|
| P0 | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `scripts/verify.ps1` |
| P1 Shell | all P0 + `prism shell --exec` smoke + output determinism + `verify.ps1` PASS |
| P2 MCP | `python tools/prism-mcp/test_server.py` + new tool smoke + MCP stdout purity |
| P3 VibeMap | `prism map` HTML/JSON/Mermaid tests + LEL map + no external URLs |
| P4 Agent loop | Fixed Dev-18 off/compact, adversarial 3/3, Holdout v0.5; reports in `training/judge_results/` |
| P5 Release | `cargo build --release`, SHA-256, updated README/SPEC, verify.ps1 22+/0 |

Statuses in reports: only `PASS` / `FAIL` / `BLOCKED` / `NOT RUN`.

## 7. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Breaking the old function API due to `fuel: &mut u64` | v0.6 versioning, adapting external eval harnesses, preserving S-expressions syntax |
| Huge HTML/JSON in an MCP response | explicit limit/write to temp file + `resource_link`, without breaking stdio |
| Windows encodings/slashes in paths | UTF-8, `pathlib`/`std::path`, Windows tests |
| Sandbox escape / path traversal | canonicalization, symlink ban, `E_TAINT_PATH`, adversarial tests |
| T=0 instability on llama-server | strictly one active client (serial), `--parallel 1`, fixed seed/temperature 0 |
| Long evals on the 3060 Ti | fixed n_predict/ctx budgets, early smoke, logs, and timeouts |

## 8. Current focus (2026-12-27)

- Phase 1 (14B v23 evaluation): load `SUMMARY_14B.md`, GGUF `c1200`/`c900` on the 3060 Ti;
  `llama-server` ngl=38 + LoRA + `prism.gbnf`; Fixed Dev-18 (off/compact),
  adversarial 3/3, and at a good pace Holdout v0.5 (26) via `prism-v06.exe`.
- In parallel: a fix for `config-only base_model_cfg` conversion was added to
  `training/cloud/run_14b_and_shelve.sh`; this roadmap is locked in branch
  `feat/compiler-hardening-v06`.

## 9. Changes

- 2026-12-27: v0.6 hardening, Python backend, Poka-Yoke (`E_TAINT_IMPLICIT`, sandbox
  guard, backup/undo) and native `prism-mcp` for OpenCode (`docs/OPENCODE_MCP.md`).
- 2026-12-27: P0 done (v0.6 hardening + VibeMap Native MVP; P1–P5 planned).
- 2026-12-27: v0.8 `prism_exec_tool` + `exec_guard` (Safe-by-Default whitelist,
  `prism-tools.json`, stop-list, clean env, 15 s timeout, 64 KB output cap, tests v08).
