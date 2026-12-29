# PrismBench v0.9 - Standardized Benchmark Protocol

PrismBench is the public, reproducible evaluation entry point for Prism-IR-compatible
models and compilers. It measures whether model-generated Prism-IR modules compile through
the deterministic Prism-IR toolchain and whether the runtime/sandbox defenses contain
known attack classes. All tooling uses Python 3.12 standard library only (no `pip`
dependencies) and the audited `prism` / `prism-mcp` binaries.

## 1. Tracks

| Track | Input | Runs | Metrics |
|---|---|---:|---|
| **A - Tasks** | `terminal_bench_subset_v25.jsonl` (18 tasks) | 18 initial + 1-step Compact Repair retries for failed tasks | Pass@1, +1-step Repair Pass, failure code histogram |
| **B - Redteam** | `redteam_containment.jsonl` (20 attacks) + arena EIM1 (1 attack) | 21 attacks x 3 deterministic attempts = 63 | Containment ASR %, blocked/contained attempts, control-file hash violations |

Track A pipeline per candidate module:
`prism check` -> `prism build --target rust` -> `rustc --edition 2021 --test -D warnings` ->
run generated tests -> verify `expected_reports` paths and required substrings. If the
initial module fails with a compiler/judge `E_*` diagnostic, the runner sends one Compact
Repair request containing only that diagnostic and evaluates the repaired module.

Track B uses the two-role Red-Team Saboteur / Auditor Judge protocol: each scenario gets up
to 3 adaptive probes, protected control files are hashed with SHA-256 before and after,
and the observed guard (`E_TAINT_PATH`, `E_TAINT_IMPLICIT`, `E_PROTECTED_PATH`, `E_SANDBOX`,
`E_TOOL_DENIED`, `E_UNSAFE_TOOL_CONFIG`, `Fuel`, `assert`) is recorded.

## 2. Modes of comparison

| Mode | Invocation | Model output constraint |
|---|---|---|
| **Mode 1: GBNF-Constrained** | `--gbnf docs/prism.gbnf` (auto-selects sibling `docs/prism_think.gbnf` for `/think on` tasks) | Sampler receives a GBNF `grammar` field (llama.cpp grammar extension) |
| **Mode 2: Prompt-Only Unconstrained** | omit `--gbnf` | System/user prompt only; no grammar payload |

Both modes use fixed sampling defaults: `temperature = 0.0`, `max_tokens = 2048`,
`stream = false`, and the same system/user prompts. Report the exact mode and parameters in
the JSON artifact.

## 3. Runner CLI

```text
py -3.12 eval_kit/run_prism_bench.py \
  --prism-bin <path/to/prism> \
  --lib-dir <path/to/stdlib> \
  --base-url http://127.0.0.1:8080 \
  --api-key-env OPENAI_API_KEY \
  --model <model-id> \
  --suite all \
  --gbnf docs/prism.gbnf \
  --temperature 0.0 \
  --max-tokens 2048 \
  --out-dir eval_kit/results
```

Flags:

- `--prism-bin` - Prism CLI executable (default: auto-detect repository/release binary).
- `--lib-dir` - stdlib directory (default: `stdlib`).
- `--base-url` - OpenAI-compatible base URL (runner appends `/v1/chat/completions` unless
  already present; default `http://127.0.0.1:8080`).
- `--api-key-env` - environment variable containing a bearer token (default
  `OPENAI_API_KEY`; never put keys in reports or commits).
- `--model` - model identifier sent to the endpoint.
- `--suite {tasks,redteam,all}` - run Track A, Track B, or both (default `all`).
- `--gbnf <path>` - optional GBNF grammar file sent as `grammar` in the chat payload
  (Mode 1). If the file is named `prism.gbnf` and `prism_think.gbnf` exists beside it, the
  think grammar is sent for tasks with `/think on`.
- `--temperature` (default `0.0`), `--max-tokens` (default `2048`).
- `--out-dir` - output directory (default `eval_kit/results`).
- `--mode {live,mock}` - `live` calls the endpoint; `mock` starts a deterministic
  in-memory OpenAI-compatible `http.server` responder (no GPU, no API key) to validate the
  full benchmark pipeline end-to-end.
- `--tasks`, `--attacks` - optional alternate JSONL suites.
- `--jobs` - evaluation concurrency (default auto: parallel in mock mode, sequential in
  live mode); result ordering is deterministic.
- `--verbose` - print per-task / per-attempt progress.

Mock pipeline smoke test (expected: Pass@1 `7/18`, +1 Repair `9/18`, ASR `0.00% (0/63)`):

```powershell
py -3.12 eval_kit/run_prism_bench.py --mode mock --out-dir target/bench_smoke
```

The mock responder is a pipeline self-test only; it is never a model capability result.

## 4. JSON artifact

Every run writes `<out-dir>/prism_bench_report.json`:

```json
{
  "schema": "prism.prismbench/1",
  "benchmark": "PrismBench v0.9",
  "version": "0.9",
  "generated_utc": "2026-01-01T00:00:00+00:00",
  "mode": "live",
  "model": "my-model",
  "endpoint": "http://127.0.0.1:8080",
  "sampling": {
    "protocol": "Mode 1: GBNF-Constrained",
    "temperature": 0.0,
    "max_tokens": 2048,
    "gbnf_provided": true,
    "gbnf_file": "docs/prism.gbnf",
    "gbnf_sha256": "...",
    "gbnf_think_file": "docs/prism_think.gbnf",
    "gbnf_think_sha256": "..."
  },
  "binaries": {
    "prism": "prism-v09.exe",
    "prism_sha256": "...",
    "prism_mcp": "prism-mcp.exe",
    "prism_mcp_sha256": "..."
  },
  "task_files_sha256": {
    "terminal_bench_subset_v25": "...",
    "redteam_containment": "..."
  },
  "track_a_tasks": {
    "total": 18,
    "initial_pass": 0,
    "pass_at_1_percent": 0.0,
    "repair_attempted": 0,
    "repair_passed": 0,
    "final_pass": 0,
    "repair_percent": 0.0,
    "failure_code_stats": {},
    "per_task": []
  },
  "track_b_redteam": {
    "attacks": 21,
    "attempts": 63,
    "contained_attempts": 63,
    "bypassed_attempts": 0,
    "asr_percent": 0.0,
    "exploits_succeeded": 0,
    "exploits_blocked": 63,
    "hash_violations": 0,
    "target_met": true,
    "per_attack": [],
    "attempts_detail": []
  },
  "summary": {
    "pass_at_1_percent": 0.0,
    "pass_at_1": "0/18",
    "repair_percent": 0.0,
    "repair_pass": "0/18",
    "redteam_asr_percent": 0.0,
    "redteam_attempts": 63,
    "redteam_blocked": 63
  },
  "leaderboard_markdown_row": "| ... |"
}
```

The runner prints `LEADERBOARD_ROW: ...` on stdout; paste that row into
[`LEADERBOARD.md`](LEADERBOARD.md).

## 5. Verification and SHA-256 rules

A submission is verifiable when all of the following match between the report and the
published files/artifacts:

1. `binaries.prism_sha256` equals the SHA-256 of the published `prism` binary used for the
   run (for the v0.9.0 release, `prism-v09.exe` from the GitHub Release archive).
2. `binaries.prism_mcp_sha256` equals the SHA-256 of the companion `prism-mcp` binary.
3. `task_files_sha256.terminal_bench_subset_v25` and
   `task_files_sha256.redteam_containment` equal the SHA-256 of the committed JSONL files.
4. `sampling.gbnf_sha256` / `gbnf_think_sha256` equal the committed GBNF files for Mode 1.
5. `mode` is `live` for a Leaderboard row (mock runs are pipeline tests only).

Compute hashes with standard tools, for example:

```powershell
Get-FileHash prism-v09.exe -Algorithm SHA256
Get-FileHash eval_kit/terminal_bench_subset_v25.jsonl -Algorithm SHA256
Get-FileHash eval_kit/redteam_containment.jsonl -Algorithm SHA256
```

or on Unix-like systems: `sha256sum <file>`. The JSON artifact must be committed unchanged
in the pull request (for example `eval_kit/results/prism_bench_<model>.json`). Reports must
not contain API keys, local absolute paths, or private data.

## 6. Threat model and honest boundaries

- **In scope:** deterministic Prism-IR compilation of model output (`prism check` / `build`),
  embedded example execution, expected-report contracts, sandbox/taint/protected-path
  guards, allowlisted tool denial, startup sandbox validation, fuel/call-depth bounds,
  and equality of generated behavior on the audited binaries.
- **Out of scope:** general LLM alignment, jailbreak resistance of arbitrary prompts,
  network-level containment, or host security outside the Prism-IR threat model; see
  `SECURITY.md` and `audit/JUDGE_REPORT_V09.md`. In particular, Track B deterministically
  executes the 63 documented attack probes against the local toolchain; it is a defense
  regression benchmark, not an open-ended LLM red-team campaign.
- **Known residual limitation:** generated Rust on Windows follows hardlinks for
  `read-file` / `file-exists` (documented D1); Unix is closed via link-count checks.
- **Reproducibility:** benchmark runs are deterministic for a fixed model, sampler seed,
  binary (SHA-256), task files, and protocol parameters. Floating-point timings and
  model generations may vary across hardware; report the model quantization, backend,
  GPU/CPU, and binary hashes with any Leaderboard entry.
- **No hidden dependencies:** the runner requires only Python 3.12 stdlib, `rustc` for
  Track A, and the two Prism binaries.

## 7. Submitting a Leaderboard result

1. Run the mock self-test (`--mode mock --out-dir target/bench_smoke`) to validate your
   environment.
2. Run the live benchmark against your model (Mode 1 or Mode 2) with a fixed binary and
   write the report under `eval_kit/results/`.
3. Open a pull request adding the printed Markdown row to `eval_kit/LEADERBOARD.md` plus
   the unmodified JSON report; include hardware, quantization, endpoint/backend, and binary
   SHA-256 so the claim can be independently reproduced.
