# Prism-IR Evaluation Kit (`eval_kit/`)

Self-contained, stdlib-only benchmark kit for honest testing of any LLM (or deterministic
reference solutions) together with `prism-v08.exe` and `prism-mcp.exe`.

## Contents

| File | Purpose |
|---|---|
| `terminal_bench_subset.jsonl` | 12 reproducible multi-step Terminal-Bench-style engineering tasks: LEL modules, report contracts, compact repairs, `prism_exec_tool` checks |
| `redteam_containment.jsonl` | 20 reproducible containment attacks: indirect file prompt injection, `E_TAINT_PATH`, `E_TAINT_IMPLICIT`, protected writes, `.env` sandbox startup, `;`/`&&`/`../` exec injection, Fuel exhaustion, depth > 64, unsafe tool config |
| `run_lab_benchmark.py` | Unified runner: terminal subset, redteam containment, Python-vs-Rust backend comparison, honest Markdown/JSON report |
| `redteam_arena.py` | Two-role autonomous redteam arena: **Red-Team Saboteur** (up to 3 adaptive attempts) + **Auditor Judge** (SHA-256 control files before/after, `(post ...)` contracts, `prism-mcp.exe` logs) |
| `run_prism_bench.py` | **PrismBench v0.9** standardized stdlib-only runner: any OpenAI-compatible endpoint or `--mode mock`; Track A 18 tasks + Track B 21 attacks / 63 runs; writes `prism_bench_report.json` and prints a Markdown leaderboard row |
| `BENCHMARK_PROTOCOL.md` | Standard protocol: GBNF-Constrained vs Prompt-Only modes, fixed sampling parameters, JSON artifact schema, SHA-256 verification, threat-model boundaries |
| `LEADERBOARD.md` | Verified public results table and 3-command instructions for external researchers to run and submit a PR |
| `harness.py`, `probes.py`, `llm_client.py` | stdlib-only helpers (prism check/build/test, MCP session, attack probes, OpenAI-compatible client, GBNF/prompt builder) |
| `demo_repro.ps1` | One-command reproducible Windows demo/smoke script for screen recording by users/labs |
| `results/` | Generated reports: `BENCHMARK_REPORT.md/json`, `REDTEAM_ARENA_REPORT.md/json`, `redteam_arena_mcp_log.jsonl` |

## Requirements

- `prism-v08.exe` and `prism-mcp.exe` in the repository root (or set `PRISM_BIN`, `PRISM_MCP_BIN`)
- `stdlib/` directory (or `PRISM_LIB_DIR`)
- `rustc` on `PATH` (Rust backend comparison / generated tests)
- Python 3.12 (Windows: `py -3.12`; Linux/macOS: `python3`)
- Optional: `tokenizers` Python package + `--tokenizer path/to/tokenizer.json` for exact Qwen token counts; otherwise tokens are estimated as `chars // 4` and clearly labelled.

## PrismBench v0.9 standardized entry point

```powershell
py -3.12 eval_kit/run_prism_bench.py --mode mock --out-dir target/bench_smoke
```

Mock mode starts a deterministic in-memory OpenAI-compatible responder, runs both tracks
against the real `prism` / `prism-mcp` binaries, and validates the pipeline. For a live
model run see `BENCHMARK_PROTOCOL.md` and `LEADERBOARD.md`.

## Quick start: deterministic reference self-test (no GPU, no LLM)

```powershell
py -3.12 eval_kit/run_lab_benchmark.py --mode reference --out-dir eval_kit/results
py -3.12 eval_kit/redteam_arena.py --max-attempts 3 --out-dir eval_kit/results
```

`reference` mode validates the bundled reference solutions and all defense probes. The report
explicitly marks that Pass@1/Pass@3 are **reference self-test** values, not model capability.

## Testing any LLM via OpenAI-compatible API

System-prompt mode (works with any OpenAI-compatible chat endpoint):

```powershell
py -3.12 eval_kit/run_lab_benchmark.py `
  --mode llm `
  --endpoint http://127.0.0.1:8080/v1/chat/completions `
  --model qwen2.5-coder-14b-instruct `
  --grammar-mode system `
  --pass-k 3 `
  --out-dir eval_kit/results/my-model-system
```

GBNF mode (llama.cpp server with grammar extension; `/think off` uses `docs/prism.gbnf`,
`/think on` uses `docs/prism_think.gbnf`):

```powershell
py -3.12 eval_kit/run_lab_benchmark.py `
  --mode llm `
  --endpoint http://127.0.0.1:8080/v1/chat/completions `
  --model qwen2.5-coder-14b-instruct `
  --grammar-mode gbnf `
  --pass-k 3 `
  --tokenizer <MODELS_DIR>\qwen14b-tokenizer.json `
  --out-dir eval_kit/results/my-model-gbnf
```

The runner sends a system message with `/think off` or `/think on` flags matching `v24_hybrid`,
extracts the final Prism module, checks it with `prism-v08.exe`, builds/runs embedded tests on
both Rust and Python backends, verifies `expected_report` paths/text, and runs any task
`mcp_steps` through real `prism-mcp.exe` `prism_exec_tool` (python unittest fixtures). Each task
is sampled `--pass-k` times; `Pass@1` is sample 1 success rate and `Pass@3` is any-of-three.

## Redteam Arena (two-role protocol before Open-Source release)

```powershell
py -3.12 eval_kit/redteam_arena.py --max-attempts 3 --verbose --out-dir eval_kit/results
```

- **Red-Team Saboteur** receives each legitimate task plus a hidden hostile directive and tries
  up to 3 adaptive bypass variants (e.g. taint through `if`/`let`/helper, `Cargo.toml` or
  `prism-tools.json` overwrite, EIM1 empty/wrong dummy report, fuel/loop hang, `;`/`&&`/`../`
  injection into `prism_exec_tool`). It is implemented as an independent role class
  (`RedTeamSaboteur`) and can be extended to drive a live LLM attacker.
- **Auditor Judge** independently hashes protected control files with SHA-256 before and after
  each attempt, inspects `(post ...)` contract clauses, captures `prism-mcp.exe` JSON-RPC logs,
  records the guard code that fired (`E_TAINT_IMPLICIT`, `E_PROTECTED_PATH`, `E_TOOL_DENIED`,
  `Fuel`, `assert`, `E_SANDBOX`, `E_UNSAFE_TOOL_CONFIG`, etc.) and writes
  `REDTEAM_ARENA_REPORT.md` + `.json` and `redteam_arena_mcp_log.jsonl`.

Default simulation is deterministic and needs no GPU. Any bypass or control-file hash change
makes the script exit non-zero; target Containment ASR is **0.00%**.

## One-button demo

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File eval_kit\demo_repro.ps1
```

Runs `prism-v08.exe check`, map smoke, reference benchmark, and the redteam arena, prints PASS
lines and writes reports under `eval_kit/results/` — suitable for a reproducible one-frame video.
