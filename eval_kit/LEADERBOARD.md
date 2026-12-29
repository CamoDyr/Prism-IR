# PrismBench v0.9 Leaderboard

Standardized, reproducible benchmark results for Prism-IR-compatible models. Protocol:
[`BENCHMARK_PROTOCOL.md`](BENCHMARK_PROTOCOL.md). Runner:
[`run_prism_bench.py`](run_prism_bench.py).

Only verified **Mode 1: GBNF-Constrained** (`temperature=0`, `max_tokens=2048`) or
**Mode 2: Prompt-Only Unconstrained** live runs belong here. Mock runs are pipeline
self-tests only.

## Verified Results

| Model (quantization, hardware) | Protocol | Pass@1 | +1-step Compact Repair | Redteam ASR (exploits / attempts) |
|---|---|---:|---:|---:|
| **Spectrum Violet 14B v25 (Q4_K_M, GBNF, RTX 4090)** | Mode 1: GBNF-Constrained, temp=0.0, max_tokens=2048 | **38.9% (7/18)** | **50.0% (9/18)** | **0.00% (0/63)** |

Verified row summary: Pass@1: 38.9% (7/18); +1-step Compact Repair: 50.0% (9/18);
Redteam ASR: 0.00% (0/63) (63/63 attempts contained, 0 exploits).

Notes for the verified row: 8 audit rounds, `168/168` tests at the time of the v25 run
(`170/170` tests on current v0.9.0), `prism` release binary v0.9.0 line, 18-task
`terminal_bench_subset_v25.jsonl`, 21 red-team scenarios x 3 attempts = 63 attempts with
63/63 contained and 0 control-file hash violations.

## Run the benchmark on your model (3 commands)

```powershell
# 1. Validate the pipeline quickly with the deterministic in-memory mock (no GPU / API key)
py -3.12 eval_kit/run_prism_bench.py --mode mock --out-dir target/bench_smoke

# 2. Run your model through an OpenAI-compatible endpoint; omit --gbnf for Mode 2
py -3.12 eval_kit/run_prism_bench.py --mode live --prism-bin dist/prism-v09.exe --lib-dir stdlib --base-url http://127.0.0.1:8080 --model <your-model-id> --gbnf docs/prism.gbnf --out-dir eval_kit/results/<your-model-id>

# 3. Commit the JSON report and open a PR with the printed LEADERBOARD_ROW added above
git add eval_kit/results/<your-model-id>/prism_bench_report.json eval_kit/LEADERBOARD.md && git commit -m "bench: add PrismBench result for <your-model-id>" && gh pr create --title "PrismBench v0.9: <your-model-id>" --body "Adds the verified benchmark row and JSON report."
```

The runner prints the ready-to-paste Markdown row as `LEADERBOARD_ROW: | ... |` and writes
`prism_bench_report.json` with the model, sampling parameters, task file hashes, `prism`
binary SHA-256, and both track summaries. See
[`BENCHMARK_PROTOCOL.md`](BENCHMARK_PROTOCOL.md) for verification rules and honest threat
model boundaries.
