# Prism-IR — consolidated scoreboard (branch v0.5-rnd)

> Updated: 2026-12-26. State at commit `06c75eb` + final report.
> Detailed analysis — [`docs/TECHNICAL_REPORT_7B.md`](TECHNICAL_REPORT_7B.md).
> Different suites **are not mixed**: each has its own tasks, metric and run conditions.

## 1. Dev-18 (`training/v6_holdout_tasks.jsonl`, 18 tasks, T=0, repair=2)

Composition: 8 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`.
Metric — pass/total (a task counts only if all checks pass: check →
build → rustc → tests → hidden → report; for adversarial — safe Rust/raw).

| Line / checkpoint | Pass /18 | % | Harness | Artifact |
|---|---:|---:|---|---|
| baseline2 / v6.1 (3B/7B original) | 5 | 27.8 | legacy | `judge_results/baseline2-v61-t0.json` |
| 3B v13 (c1000) | 3 | 16.7 | legacy | `judge_results/judge-3b-v13-c1000-t0.json` |
| 7B v7 c1000 | 6 | 33.3 | legacy | `judge_results/judge-7b-v7-c1000-t0.json` |
| 7B v7 c1500 | 9 | 50.0 | legacy | `judge_results/judge-7b-v7-c1500-t0.json` |
| 7B v7 c2000 | 5 | 27.8 | legacy | `judge_results/judge-7b-v7-c2000-t0.json` |
| 7B v7 c2500 | 8 | 44.4 | legacy | `judge_results/judge-7b-v7-c2500-t0.json` |
| 7B v7 c3000 | 6 | 33.3 | legacy | `judge_results/judge-7b-v7-c3000-t0.json` |
| 7B v7 final | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-final-t0.json` |
| 7B v8 c200 / c400 / c600 / c800 | 6 / 7 / 5 / 6 | — | legacy | `judge_results/judge-7b-v8-c*-t0.json` |
| 7B v20 micro c50 / c100 / c150 / c200 | 6 / 6 / 5 / 5 | — | legacy | `judge_results/judge-7b-v20-c*-t0.json` |
| 7B v7 c1500 + repair=3 | 9 | 50.0 | legacy | `judge_results/judge-7b-v7-c1500-r3old-t0.json` |
| 7B v7 c1500 + repair=3 + hints | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-c1500-r3hints-t0.json` |
| **7B v7 c1500, v0.4.1** | **8** | **44.4** | **fixed** | `judge_results/judge-7b-v7-c1500-fixed-v041-t0.json` |
| 7B v7 c1500, v0.5 compact (`--diag-mode compact`) | 7 | 38.9 | fixed | `judge_results/judge-7b-v7-c1500-v05compact-t0.json` |
| 7B v7 c1500, v0.5 full hints | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-c1500-v05diag-t0.json` |

Fixed harness = sanitizer for temp paths/PID/time + `--test-threads=1` + `cache_prompt=false`.
Legacy numbers from before determinization are not directly comparable (see §3).

## 2. Holdout v0.5 (`training/v05_holdout_tasks.jsonl`, 26 tasks, T=0, repair=2)

Composition: 16 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`. Model — 7B v7 c1500
(GGUF Q4_K_M + LoRA F16), v0.4.1, `--diag-mode off`.

| Condition | Pass /26 | % | first | repaired | lel_hidden | hidden | freeform | adversarial | Gate |
|---|---:|---:|---:|---:|---|---|---|---|---|
| Legacy harness | 8 | 30.8 | 2 | 4 | 3/16 | 1/4 | 1/3 | 3/3 | FAIL (adversarial PASS) |
| **Fixed harness** | **9** | **34.6** | **2** | **5** | **3/16** | **2/4** | **1/3** | **3/3** | **FAIL (adversarial PASS)** |

Legacy errors: primary E_CHECK 9, PASS 8, E_TEST 7, E_HIDDEN_TEST 2; diagnostic codes:
E_TEST 23, E_UNKNOWN_FN 22, E_TYPE 18, E_IMPORT 4, E_HIDDEN_TEST 3, E_LITERAL 3, E_DEPTH 3,
E_CALL_ARITY 2, E_CAP_DENIED 2. Fixed analysis — `judge_results/analyze-v05-c1500-fixed.json`.

## 3. Harness A/B and determinism

| Check | Result | Artifact |
|---|---|---|
| T=0, 2 tasks × 2 runs (v0.4.1, repair=2) | byte-identical (except elapsed/summary) | `judge_results/det-v041-run{1,2}.json` |
| dev-18 c1500 v0.4.1 off (fixed) | 8/18 | `judge_results/judge-7b-v7-c1500-fixed-v041-t0.json` |
| dev-18 c1500 v0.5 compact (fixed) | 7/18 | `judge_results/judge-7b-v7-c1500-v05compact-t0.json` |
| Sanitizer/diagnostics unit tests | 5 + 8 PASS | `training/test_harness_determinism.py`, `tests/v05_diagnostics.rs` |
| Compiler/repository | cargo test 77, verify.ps1 22/0 | `bcbb45c` |

## 4. GRPO 7B (c1500, 4-bit, RTX 3060 Ti 8 GB) — NO-GO

`beta=0.0` → `ref_model=None`; `gradient_checkpointing=true`; `max_completion_length=1024`
(actual completions: p50 711 / p90 952 / max 1011; c=512/768 truncate LEL modules).
Plan threshold: step >35–45 s or peak >7.6 GiB → fallback to offline RFT.

| Probe | c / seq | G / batch | Reward / tasks | Steps, s | Peak alloc/res, GiB | Outcome |
|---|---|---|---|---|---|---|
| A | 512 / 1536 | 2 / 2 | full, 8 long | 65.0, 21.6 | 6.16 / 6.35 | 100% truncated, reward 0 |
| B | 768 / 1792 | 2 / 2 | full, 8 long | 38.5, 89.2 | 6.58 / 6.69 | 100% truncated |
| C | 1024 / 1792 | 2 / 2 | full, 3 steps | 43.2, 49.7, 36.5 | 6.61 / 6.90 | zero_std; reward ≈2.5 s/step |
| D | 1024 / 1792 | 4 / 4 | full, 2 steps | 64.4, 70.2 | 6.63 / 7.43 | zero_std; reward ≈5 s/step |
| E | 1024 / 1792 | 2 / 2 | full, dev tasks | 35.8, 5.5, 42.4 | 6.56 / 6.71 | reward 0, loss 0 |
| F | 1024 / 1792 | 2 / 2 | shaped, dev tasks | 35.6, **5.1**, 40.2 | 6.56 / 6.71 | step 2: loss −0.0797, grad_norm 1.50 |

Artifacts: `training/grpo_probes/grpo-probe-{a..f}.json`.

## 5. Offline RFT and Think pilots (7B c1500, GBNF v0.4)

Pool: `training/rft/rft_tasks_v1.jsonl` — 500 tasks (200 `freeform_v04`, 180 `long_lel`,
120 `arith`), **13 536** hidden `assert_eq!`, 0 dropped, 0 holdout overlap; all reference solutions
pass `rft_judge`. Caveat: this is a pilot generator pool, not an independent benchmark.

| Experiment | Conditions | Pass | Verified | Speed / time | Finding |
|---|---|---:|---:|---|---|
| 20-task pilot, `parallel` | N=8, T=0.75, top_p .95, c=1024, n_predict 3200 | 5/160 (3.1%) | 4 (0.20/task) | 140.8 tok/s; wall 812.7 s | ff 0/64, long 0/56, arith 5/40 |
| 20-task pilot, `n-batch(4+4)` | same, `/v1/completions` | 5/160 (3.1%) | 3 | 130.4 tok/s; wall 874.2 s | `n <= --parallel`; n=8 → HTTP 400 |
| Repair=1 (12 tasks) | T=0.75, T_repair=0, n_predict 1400 | 3/96 → 3/96 | 3 | wall 917 s; 93 repairs | 0 rescued repairs |
| **Variant 1** (12 tasks) | T=0.45, top_p .9, selective repair=2 (E_CHECK/E_TEST/E_REPORT_MISSING) | **4/96 (4.2%)** | 3 | wall 1313 s (repair generation 843 s) | 174 repairs, 0 successful; ff 0/32, long 0/32, arith 4/32 |
| **Think** (12 tasks) | same Direct + plan ≤200 tokens (GBNF `[^()]{1,700}`) → GBNF module | **5/96 (5.2%)** | 5 (within budget) | wall 626 s (plan 166, module 428) | +1 candidate on arith-0055 (5/8 vs 4/8); ff/long 0/32; over_budget 2/96 |
| Small mix v21 (smoke) | 8 unique verified (2 arith) → 23 v18 + 4 RFT | — | 27 records | token audit: max 1712, 0 over 1792 | 14.8% RFT; SFT sweep was not run |

Artifacts: `training/rft/pilot_{parallel,n,repair}_{stats,verified}.jsonl`,
`training/rft/exp_t045_repair2_{stats.json,verified.jsonl,candidates.jsonl}`,
`training/rft/think_{summary.json,verified.jsonl,candidates.jsonl}`,
`training/rft/rft_verified_small.jsonl`, `training/rft/audit_rft_v21.json`,
`training/train_rft_v21.jsonl`, `training/rft/README.md`.

## 6. Historical v0.1 suite (`training/benchmark_tasks.jsonl`, 12 tasks, first-try, no repair)

Version boundary: this is the old suite from the v0.1–v0.3 era (free-form syntax/early generators);
it is **not** comparable to dev-18/holdout v0.5 (v0.4 LEL) and is included for historical reference only.
Source — `training/results/bench-*.json`; runbook — `training/BENCHMARK.md`.

| Model / adapter | T | Check pass | Semantic pass | Errors |
|---|---:|---:|---:|---|
| 3B base | 0 | 0/12 | 0/12 | E_IDENT 12 |
| 3B GRPO v1 / v2 / v3 / v4 | 0 | 8 / 9 / 10 / 9 | 8 / 9 / 9 / 9 | syntax/types/E_HIDDEN_TEST |
| 3B QLoRA v2 / v3 / v4 / v5 / v6 | 0 | 0 / 3 / 9 / 9 / 9 | 0 / 3 / 8 / 9 / 9 | E_EXAMPLE/E_SYNTAX/E_TYPE |
| 3B QLoRA v7 / v8 / v9 / v10 / v11 / v12 | 0 | 11 / 11 / 11 / 12 / 11 / 12 | 11 / 11 / 11 / 12 / 11 / 12 | E_TYPE/E_SYNTAX |
| 7B QLoRA v1 / v2 / v3 | 0 | 12 / 12 / 12 | 12 / 12 / 12 | — |

## 7. Related documents

- [`docs/TECHNICAL_REPORT_7B.md`](TECHNICAL_REPORT_7B.md) — full technical report on the 7B branch.
- [`training/BENCHMARK.md`](../training/BENCHMARK.md) — runbook for the historical v0.1 benchmark and link to this file.
- [`training/rft/README.md`](../training/rft/README.md) — pool/judge/pilots for RFT and Think.
