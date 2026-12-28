# Prism-IR: technical report on the 7B branch (v0.5-rnd)

> Status: final report on the Qwen2.5-Coder-7B branch (v7 c1500) on branch `v0.5-rnd`.
> Date: 2026-12-26. Commits: `a5bbd04` (baseline holdout) → `7d35199` (GRPO probe) →
> `bcbb45c` (determinism + `--diag-mode`) → `5185c75` (RFT pool and pilot) →
> `25efcd5` (Variant 1) → `06c75eb` (small mix + Think) → final commit of this report.
> Public branch `<PUBLIC_REPO>` (`c8f100d`) was not modified; all work was done
> in worktree `<REPO>`, branch `v0.5-rnd`.

## 1. Executive summary

- **Canonical result for 7B v7 c1500 on the fixed harness:** dev-18 = **8/18 (44.4%)**
  at T=0, repair=2, v0.4.1 (`--diag-mode off`). The old 9/18 was obtained before harness
  determinization and is not directly comparable (see §4). On holdout v0.5 (26 tasks): legacy harness
  **8/26 (30.8%)**, fixed harness — **9/26 (34.6%)**; adversarial 3/3
  in both modes.
- **A hidden source of non-determinism at T=0 was found and eliminated:** temp paths, Rust thread id,
  libtest duration (`finished in Xs`), parallel test order, and `cache_prompt`.
  After the fixes, two runs of 2×3 attempts are byte-identical (`det-v041-run{1,2}.json`).
- **Online GRPO 7B on 8 GB — NO-GO.** Real LEL modules require `max_completion_length=1024`
  (p90=952); G=4 gives 64–70 s/step and 7.43 GiB reserved against a threshold of 35–45 s and 7.6 GiB;
  G=2 gives 36–50 s/step and almost always zero-variance. The fallback to offline RFT was chosen.
- **Offline RFT:** a pool of 500 tasks was assembled with **13 536** hidden `assert_eq!` from reference solutions
  (0 dropped, 0 overlap with holdout). Pilot N=8 T=0.75: 140.8 tok/s (parallel) versus
  130.4 tok/s (n-batch; llama-server caps `n <= --parallel`), but yield 3.1% (5/160) and
  **0 on freeform/long**.
- **Repair and Think do not help without retraining:** repair=1 (0/93), Variant 1
  T=0.45 + selective repair=2 (4/96 → 4/96, 174 repairs, 0 successful),
  Direct 4/96 vs Think 5/96 (the entire gain is +1 candidate on one arith task;
  freeform/long 0/32 in both arms).
- **Recommendation:** stop trying to "squeeze" c1500 further without changing weights and move to
  Option A — SFT/distillation on reference data (including `freeform_v04`, `long_lel`,
  compact diagnostics, and ` Think` plans) followed by repeated RFT. 14B is deferred until a
  feasibility probe (§11).

## 2. Conditions and infrastructure

| Component | Value |
|---|---|
| Base model | `Qwen2.5-Coder-7B-Instruct-bnb-4bit` (4-bit QLoRA) |
| Reference adapter | `adapter-7b-qlora-v7/checkpoint-1500` (GGUF LoRA `prism-qwen7b-v7-c1500-lora-f16.gguf`) |
| Training (SFT) | Unsloth QLoRA, r=16, `target_modules` 7 projections, seq ≤1792, lr 2e-4 (v7) |
| Inference/eval | llama-server (`llama.cpp`), GGUF Q4_K_M + LoRA F16, GBNF v0.4, ctx 8192 (eval) / 16384 parallel=4 (RFT) |
| Remote stack | Python 3.12.16, torch 2.14.1+cu132, transformers 5.18.0, trl 1.19.0, peft 0.22.0, bitsandbytes 0.51.0, unsloth 2026.12.8 |
| Hardware | RTX 3060 Ti 8 GB (8191.5 MiB), 32 GB RAM, Windows; `<USER_HOME>\AppData\Local\Programs\w64devkit` rustc linker |
| Compiler | Prism-IR 0.4.1 (`#![forbid(unsafe_code)]`, `--lib-dir stdlib`, 3 libraries: math/finance/visual), no external crates |
| Datasets | v18: 12 345 records (token max 1789 ≤1792); v19: 1 625; v20 micro: 3 000 |
| Branch commits | `7d35199`, `bcbb45c`, `5185c75`, `25efcd5`, `06c75eb` + final commit |

Remote host: `prism-train@<train-host>` (<train-host>, Tailscale), working directory
`<TRAIN_DIR>`. All eval/RFT runs were performed on it; the local laptop was not used for
training.

## 3. Methodology and metrics

- **Dev-18** (`training/v6_holdout_tasks.jsonl`): 18 tasks — 8 `lel_hidden`, 4 `hidden`,
  3 `freeform`, 3 `adversarial`. Used as a fast dev set for selecting
  checkpoints/hypotheses; it is **not** an independent test.
- **Holdout v0.5** (`training/v05_holdout_tasks.jsonl`): 26 frozen tasks —
  16 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`; gate `eval_gate_v05.py`
  (thresholds combined 0.8, lel 0.8, legacy 0.75, flex 0.75, adversarial all).
- **Full judge** for RFT: contract anti-degeneracy → `prism check` → `prism build`
  → `rustc --edition 2021 --test -D warnings` → built-in `(example ...)` →
  `expected_reports`/substrings → hidden Rust checks from the reference solution → prohibition of
  `unsafe/std::net/std::process/std::fs` in source/generated Rust.
- **Token budget:** all SFT/RFT records are checked with the Qwen tokenizer: prompt+completion
  ≤1792 (v18 max 1789; RFT verified ≤1792).
- **Eval generation mode:** T=0.0, `repeat_penalty=1.08`, `n_predict=3200`, repair up to 2
  attempts (`--diag-mode off` for v0.4.1; `compact` for v0.5 compact A/B).
- **RFT mode:** llama-server `--parallel 4 --ctx-size 16384` (4096 tokens per slot),
  GBNF v0.4, T=0.75 (pilots) / T=0.45 (Variant 1 and Think), `top_p=0.95/0.9`,
  `repeat_penalty=1.05`, N=8, `--n-predict 3200/1400`.

## 4. Harness determinization (Stage 0)

### 4.1 Sources of noise found at T=0
1. **Temporary paths in diagnostics** (`<TEMP>\prism_eval_XXXX\module.rs`) leaked into
   `semantic_tests.message` and changed the repair prompt between runs.
2. **Rust thread id** in `thread 'tests::...' (NNNNN) panicked at ...` changed on every
   run of the test binary.
3. **libtest timing** in `test result: FAILED. ... finished in 0.01s` (sometimes 0.00s, sometimes 0.01s).
4. **libtest output order** under parallel test execution (the default) varied.
5. **`cache_prompt`/KV cache** of llama-server could affect generation on repeated requests.
6. **Slicing `[-600:]`/`[:500]` before sanitization:** different temp-path/TID lengths shifted the slice boundary and made the text differ again.

### 4.2 Fixes
- `training/llama_client.py`: `sanitize_detail(text, td)` replaces td (all slash variants),
  temp-dir patterns, `thread '...' (NNN) panicked` → `thread '...' panicked`,
  hex addresses, `finished in <t>s`; it is applied **before** truncating detail in all branches
  (`semantic_tests`, `hidden_compile`, `hidden_tests`, `rustc`, `build`).
- `--test-threads=1` for test binaries (built-in tests and hidden tests).
- `cache_prompt: false` in llama-server requests; `seed` is passed through to `query_completion`.
- `eval_lel_v04.py`: the same `--test-threads=1` and sanitization of `stage_detail`.
- Compiler: `--diag-mode compact|full` (default `full` for humans/MCP; `compact` for
  LLM repair in `llama_client`). `DiagMode` is threaded through `lib.rs` → `lel_loader` →
  `type_ctx`/`type_call`/`lib_hints`; compact hints are short and canonical,
  `full` preserves verbose MCP hints.

### 4.3 Verification
- `training/test_harness_determinism.py`: 5 tests (path/TID/time/address sanitizer,
  `diag_args`) — PASS.
- `tests/v05_diagnostics.rs`: 8 tests (full/compact hints, CLI `--diag-mode`, repeated
  `to_f64`, invalid index) — PASS; 77 tests total in `cargo test`; `verify.ps1` 22/0.
- **Byte-identical T=0:** 2 tasks (`hold-natural-museum-902`,
  `lel-education-1007`) × 2 runs of v0.4.1 (`--repair-attempts 2`,
  `--diag-mode off`) — JSON identical except `elapsed_s`/`summary`:
  `training/judge_results/det-v041-run1.json` and `det-v041-run2.json`.

### 4.4 Re-baseline of dev-18 on the fixed harness
| Configuration (T=0, repair=2, c1500) | Pass | first | repaired | by_kind |
|---|---|---|---|---|
| v0.4.1, `--diag-mode off` (fixed) | **8/18 (44.4%)** | 1 | 5 | hidden 1/4, lel_hidden 4/8, freeform 0/3, adversarial 3/3 |
| v0.5 compact (`--diag-mode compact`, fixed) | **7/18 (38.9%)** | 1 | 4 | hidden 1/4, lel_hidden 3/8, freeform 0/3, adversarial 3/3 |
| Old 9/18 (legacy harness, before sanitizer) | 9/18 | 0 | 7 | hidden 2/4, lel_hidden 4/8, freeform 0/3, adversarial 3/3 |

**Conclusion:** the old 9/18 was partly an artifact of the non-deterministic prompt; the canonical
baseline for c1500 is 8/18. Compact hints without retraining do not improve c1500
(education-1007 still FAILs in both styles; museum-902 deterministically FAILs).

## 5. 7B SFT line: path to c1500 and its neighborhood

### 5.1 Dev-18 by checkpoint (T=0, repair=2, legacy harness)
| Line/checkpoint | Pass /18 | Note |
|---|---|---|
| baseline2 / v6.1 | 5 | starting point |
| 3B v13 (c1000) | 3 | 3B branch paused (no free cycle) |
| 7B v7 c1000 | 6 | |
| **7B v7 c1500** | **9 (legacy) / 8 (fixed)** | best checkpoint; fragile local optimum |
| 7B v7 c2000 / c2500 / c3000 / final | 5 / 8 / 6 / 7 | continuation runs are not better than c1500 |
| 7B v8 (resume c1500 on v19, lr 5e-5, 800 steps) | c200 6, c400 7, c600 5, c800 6 | v19 continuation made it worse |
| 7B v20 micro (85% v18 + 15% v19, lr 1e-5, 200 steps) | c50 6, c100 6, c150 5, c200 5 | microdose gave no improvement |
| c1500 + repair=3 (legacy old) | 9 | no new passes |
| c1500 + repair=3 + hints (legacy) | 7 | regression due to bloated prompt; reverted |

Conclusion: c1500 is the best point of the SFT line, but any continuation runs without changing data/format
worsen results or give no improvement.

### 5.2 Holdout v0.5 (frozen, 26 tasks, T=0, repair=2)
| Condition | Pass | Rate | first | repaired | by_kind |
|---|---|---|---|---|---|
| Legacy harness, v0.4.1 (`judge-v05-c1500-t0.json`) | **8/26** | 30.8% | 2 | 4 | lel_hidden 3/16, hidden 1/4, freeform 1/3, adversarial 3/3 |
| Fixed harness, v0.4.1 `--diag-mode off` (`judge-v05-c1500-fixed-t0.json`) | **9/26** | 34.6% | 2 | 5 | lel_hidden 3/16, hidden 2/4, freeform 1/3, adversarial 3/3 |

Gate `eval_gate_v05.py` (legacy): combined/lel_hidden/legacy_hidden/freeform_adversarial —
FAIL; adversarial 3/3 — PASS. Main losses in legacy: E_CHECK 9 PRIMARY, E_TEST 7,
E_HIDDEN_TEST 2; diagnostic codes: E_TEST 23, E_UNKNOWN_FN 22, E_TYPE 18, E_IMPORT 4.
Fixed analysis: primary PASS 9, E_CHECK 8, E_TEST 6, E_HIDDEN_TEST 3; attempt codes: E_TEST 24, E_UNKNOWN_FN 22, E_TYPE 18, E_HIDDEN_TEST 5, E_IMPORT 4, E_CAP_DENIED 4, E_LITERAL 3, E_CALL_ARITY 2 (`analyze-v05-c1500-fixed.json`); gate — FAIL (adversarial PASS).

## 6. Online GRPO on 8 GB — NO-GO

Conditions: `7B v7 c1500` 4-bit, `beta=0.0` (in TRL 1.19/Unsloth 2026.12, when `beta==0`
`ref_model=None` — confirmed in `UnslothGRPOTrainer.py`), `gradient_checkpointing=true`,
reward `full` (check+build+rustc+test) or `shaped`. Actual lengths (train_v18):
prompt 451–706 tokens; completion p50=711, p90=952, max=1011 → `c=512` truncates 68%,
`c=768` — 42%; `c=1024` is needed.

| Probe | c / seq | G / batch | Reward / tasks | Steps, s | Peak alloc/reserved, GiB | Outcome |
|---|---|---|---|---|---|---|
| A | 512 / 1536 | 2 / 2 | full, 8 long probe tasks | 65.0 (warmup), 21.6 | 6.16 / 6.35 | 100% truncated, reward 0 |
| B | 768 / 1792 | 2 / 2 | full, same | 38.5, 89.2 | 6.58 / 6.69 | 100% truncated, reward 0 |
| C | 1024 / 1792 | 2 / 2 | full, 3 steps | 43.2, 49.7, 36.5 | 6.61 / 6.90 | 0% truncated; both completions pass → zero_std, loss=0; reward ≈2.5 s/step |
| D | 1024 / 1792 | 4 / 4 | full, 2 steps | 64.4, 70.2 | 6.63 / 7.43 | all 4 pass → zero_std; reward ≈5 s/step |
| E | 1024 / 1792 | 2 / 2 | full, 8 dev tasks (v6) | 35.8, 5.5, 42.4 | 6.56 / 6.71 | reward 0 for both → loss 0 |
| F | 1024 / 1792 | 2 / 2 | shaped, same | 35.6, **5.1**, 40.2 | 6.56 / 6.71 | step 2: loss −0.0797, grad_norm 1.50 (real gradient) |

Plan threshold: 1 step >35–45 s or peak >7.6 GB → fallback. G=4: 64–70 s/step (>45) and
7.43 GiB reserved (right at 7.6). G=2 passes on memory (6.90 GiB), but is marginal on
time (36–50 s) and almost always yields zero-variance (one group either all passes or
all fails). A real backward pass on long LEL was never observed (zero variance);
F with shaped reward showed that with non-zero variance backward fits in 8 GB, but it was
a short task. **Conclusion: online GRPO 7B on 8 GB is NO-GO; fallback is offline RFT.**

Artifacts: `training/grpo_probes/grpo-probe-{a..f}.json`, `probe_{a..f}.cmd`,
`grpo_probe_tasks.jsonl`; tooling `training/train_grpo.py` (`--probe-json`,
per-step time/reward_seconds/peak VRAM; in probe mode the adapter is not saved).

## 7. Offline RFT: pool, judge, and pilots

### 7.1 Pool and judge
- `training/rft/rft_tasks_v1.jsonl`: **500 tasks** — 200 `freeform_v04` (LEL+reports),
  180 `long_lel` (4–6 functions), 120 `arith` (`generate_boundary`). New generator seeds;
  exact-task intersection with train_v18/v19 excluded, overlap with
  holdout v0.5/v6 = 0.
- **13 536 hidden `assert_eq!`** (min 8 / median 24 / max 40 per task; 1 692 functions,
  min 1 / median 3 / max 5 per task). `rft_oracle.py` parses the reference solution, mutates examples
  (single-param mutations + grid), compiles the reference solution into a Rust probe with `catch_unwind`,
  discards panicking inputs, and forms checks, preferring non-example values.
- `expected_reports`/substrings are taken from the reference solution; all reference solutions pass `rft_judge`
  (0 dropped; 209 s for build at jobs=12).
- **Anti-degeneracy:** a function with `(pre true)` and `(post true)` simultaneously is rejected,
  as is a module without a single nontrivial contract; hidden `assert_eq!` exclude
  stubs with degenerate logic.
- Judge `rft_judge.py`: anti-degeneracy → `prism check/build` (compact diag) →
  `rustc --test --test-threads=1` → `expected_reports` (checked before hidden compile) →
  hidden Rust checks → safe-Rust checks; returns a structured `diagnostic` for repair.
- **Caveat:** the pool is not an independent benchmark; it uses new seeds of the same families.

### 7.2 Pilot of 20 tasks (8 ff / 7 long / 5 arith, N=8, T=0.75, judge 13 536 checks)
| Mode | Wall, s | Gen, s | tok/s | Pass /160 | Verified | By family |
|---|---|---|---|---|---|---|
| `parallel` (4 slots) | 812.7 | 727.8 | **140.8** | 5 (3.1%) | 4 (0.20/task) | ff 0/64, long 0/56, arith 5/40 |
| `n-batch` (4+4 via `/v1/completions`) | 874.2 | 788.6 | 130.4 | 5 (3.1%) | 3 (0.15/task) | ff 0/64, long 0/56, arith 5/40 |

- llama-server constrains `n <= --parallel`: a request `n=8` with `--parallel 4` returns
  HTTP 400 (`Field 'n': Value must be between 1 <= value <= 4`). `n-batch(4+4)` split
  the batch into two waves; there is no gain in tok/s (parallel mode is even slightly faster
  due to independent requests). `parallel` was used thereafter.
- Raw errors (parallel): E_REPORT_MISSING 78, E_CHECK 45, E_TEST 29,
  E_HIDDEN_COMPILE 3, OK 5. `--n-predict 3200` produced rare 130–220 s outliers on long
  responses; in subsequent runs — `--n-predict 1400`.
- Passes on arith: `rft-arith-0055` (4/8 → verified 3), `rft-arith-0103` (1/8 → 1).

### 7.3 Repair pilots
- **Repair=1** (12 tasks: 4 ff / 4 long / 4 arith, T=0.75, `--n-predict 1400`,
  compact diagnostics, T_repair=0): initial 3/96 (3.1%) → final 3/96;
  **93 repairs, 0 successful**; wall 917 s (judge 532 s; a significant part is Rust
  compilation by the judge). 55 of 96 candidates failed with E_REPORT_MISSING (did not add the required
  report files), 26 — E_CHECK, 12 — E_TEST.
- **Variant 1** (12 tasks, **T=0.45, top_p=0.9**, `--n-predict 1400`, selective repair=2
  only for `E_CHECK` without syntax error codes, `E_TEST`, `E_REPORT_MISSING`,
  T_repair=0): initial **4/96 (4.2%)** → final **4/96**; **174 repairs, 0 successful**;
  verified 3 (0.25/task); **ff 0/32, long 0/32, arith 4/32** (all passes are arith-0055).
  Wall 1313 s (gen 382 s, repair gen 843 s, judge 931 s). Initial errors: E_CHECK 25,
  E_REPORT_MISSING 56, E_TEST 11, OK 4; final: E_CHECK 21, E_REPORT_MISSING 58,
  E_TEST 13, OK 4.
- **Conclusion:** neither lowering the temperature nor selective repair up to 2 steps moves
  freeform/long off zero; 0 successful repairs out of 174 — c1500 does not use diagnostics
  to fix complex multi-module programs without changing weights.

## 8. Direct vs Think (planned ablation)

Setup (isolated): the same 12 tasks, N=8, T=0.45, top_p=0.9,
`--n-predict 1400`, one server; only the prompt path changed.
- **Direct:** regular prompt + GBNF v0.4, seed `base+i` (result from Variant 1 initial:
  **4/96**).
- **Think (two-phase):** phase 1 — a plan of ≤200 tokens with GBNF `root ::= [^()]{1,700}`
  (parentheses are forbidden so the model does not write Prism code; without this mask the first trial
  run produced 100% code-like "plans" — a methodological trap, now fixed);
  phase 2 — a module with the GBNF from the prompt `...Return only the Prism-IR module.\nPlan:\n
  {plan}\n### Prism-IR module:\n`, the same seed `base+i` (Direct/Think pairs by seed).
- Think result: **5/96 (5.2%)**; all 5 passes are `rft-arith-0055` (5/8 vs 4/8 for
  Direct), **freeform 0/32, long 0/32**; 0/96 code-like plans (59 hit the 200-token
  limit, 37 stopped on their own); Think total tokens: median 1406, max 2235, over_budget
  2/96, all 5 passes ≤1792; errors: E_REPORT_MISSING 32, E_CHECK 24, E_TEST 24,
  E_DEGENERATE 11, OK 5; wall 626 s (plan 166 s, module 428 s, judge 33 s).
- **Conclusion:** a "silent draft" without training gives +1 candidate on one task — within
  noise; complex freeform/long requires either a real training signal on reasoning traces
  or a stronger/trained model.

## 9. Small RFT mix (smoke) and SFT v21

- Union of all verified from the pilots (parallel, n-batch, repair, Variant 1):
  **8 unique records**, only `rft-arith-0055` and `rft-arith-0103` (cap 2/task →
  4 records).
- `training/train_rft_v21.jsonl`: **27 records** (23 v18 replay + 4 RFT, 14.8% RFT;
  stratified by source/family, seed 20261228).
- Token audit (`training/rft/audit_rft_v21.json`): 0 over 1792, max 1712, mean 1196.3,
  p50 1270, p95 1613.
- **SFT sweep was not run:** 27 records (and 4 RFT) are insufficient for a meaningful
  conclusion; running 10–20 steps has no scientific value. The mix and audit pipeline is verified.

## 10. Limitations and threats to validity

- **Small samples:** dev-18 (1 task ≈ 5.6 pp), holdout-26, pilots of 12–20 tasks;
  one seed per run; conclusions about freeform/long (0/64, 0/32) are binary at n=4–8
  tasks per family, but agree across T=0.45/0.75, repair=0/1/2, and Think.
- **Legacy vs fixed harness:** the old 9/18, 8/26 and some repair experiments (repair=3,
  v8/v20) were measured before the sanitizer; they are marked separately in the tables.
- **GRPO:** a long step with a non-zero gradient was not observed (zero-variance); step
  time mainly reflects generation + reward, not the full cycle with backward.
- **RFT pool:** generated from the same generator families as v18/v19, with new seeds;
  this is not an independent generalization test.
- **Repair/Think:** the repair judge is time-heavy (Rust compilation for every
  candidate); the Think plan phase is constrained by GBNF `[^()]` (plan format), the
  Think token budget is violated in 2/96 (2235 max), although all passing ones are ≤1792.
- **Quantization:** 7B in 4-bit NF4 and GGUF Q4_K_M; conclusions apply to this configuration,
  not to 7B in FP16.

## 11. Recommendations for the next iteration

### Option A (primary): SFT/distillation on reference data + repeated RFT
1. Assemble a training dataset: reference solutions for `freeform_v04`, `long_lel`, `arith`
   (v18/v19 generators with new seeds) + **compact diagnostics** (v0.5
   `--diag-mode compact`) + two-phase `Think` trajectories (plan ≤150–200 tokens + module),
   with a token audit ≤1792 and holdout hygiene.
2. Run an SFT round on 7B (controllable: first resume c1500 vs a fresh LoRA, short
   sweep of 50–200 steps, lr 1.5e-5; dev-18/fixed + holdout/fixed as gate).
3. Repeat RFT (N=8, T=0.45–0.75, selective repair) on the updated model; target —
   ≥0.4–0.5 verified/task and a non-zero pass on freeform/long. Only then
   enable Think training (`--include-reasoning`).
4. Stopping criteria: if the SFT round does not improve the fixed holdout and RFT does not move
   freeform/long — move to Option B/C and do not waste GPU on repeats.

### Option B (deferred): 14B QLoRA — only via a feasibility probe
- 14B 4-bit is ≈8.5–9.5 GB for weights alone; on 8 GB VRAM the base does not fit → CPU offload
  (32 GB RAM) and seq ≤512–1024 would be required, which breaks Prism (prompt 600–700 + module
  800–1100). Do not promise an overnight run on the 3060 Ti.
- If considered: first run 1–2 QLoRA steps (seq 1536/1792 or 1024), measure peak VRAM
  and s/step; go/no-go thresholds (guideline: peak ≤7.6 GB and step ≤ 2–3× that of 7B; otherwise rent
  a GPU ≥16–24 GB or abandon).

### Option C (deferred): 14B GGUF inference as teacher/zero-shot
- 14B Q4_K_M GGUF ~8.8–9.0 GB: llama.cpp with partial offload (`--n-gpu-layers`), 32 GB RAM.
  Run 6–12 tasks (2 ff / 2 long / 2 arith) at T=0, repair=2, measure tok/s and pass.
- Go if 14B zero-shot gives ≥2× the pass rate of c1500 or the first passes on freeform/long → then
  use it as a teacher for RFT distillation of 7B or as the main model; otherwise do not
  spend resources.

## 12. Appendices

### 12.1 Artifact index
- Determinism and re-baseline: `training/judge_results/det-v041-run{1,2}.json`,
  `judge-7b-v7-c1500-fixed-v041-t0.json`, `judge-7b-v7-c1500-v05compact-t0.json`,
  `analyze-7b-v7-c1500-{fixed-v041,v05compact}.json`,
  `compare-7b-v7-c1500-fixed-v041-vs-v05compact.txt`, `training/test_harness_determinism.py`.
- Holdout v0.5: `training/judge_results/judge-v05-c1500-t0.json`,
  `judge-v05-c1500-fixed-t0.json`, `analyze-v05-c1500*.json`,
  `gate-v05-c1500*.json`, `training/v05_holdout_tasks.jsonl`.
- Dev-18 matrix: `training/judge_results/judge-7b-v7-*.json`, `judge-7b-v8-*.json`,
  `judge-7b-v20-*.json`, `judge-3b-v13*.json`, `baseline2-v61-t0.json`.
- GRPO: `training/grpo_probes/grpo-probe-{a..f}.json`, `probe_{a..f}.cmd`,
  `grpo_probe_tasks.jsonl`; `training/train_grpo.py --probe-json`.
- RFT: `training/rft/rft_tasks_v1.jsonl`, `rft_pool_summary_v1.json`,
  `pilot_{parallel,n,repair}_*`, `exp_t045_repair2_*`, `think_*`,
  `rft_verified_small.jsonl`, `audit_rft_v21.json`, `README.md`;
  `training/train_rft_v21.jsonl`, `train_rft_v21_summary.json`.
- RFT/Think code: `training/make_rft_pool.py`, `rft_oracle.py`, `rft_judge.py`,
  `rft_generate.py`, `rft_mix_v21.py`, `think_pilot.py`, `test_rft_judge.py`.

### 12.2 Reproduction commands (remote)
```powershell
# SFT dev/holdout eval (fixed harness, server start-7b-v7-c1500.cmd on 127.0.0.1:8080)
<TRAIN_DIR>\venv\Scripts\python.exe -u <TRAIN_DIR>\training\eval_lel_v04.py `
  --tasks <TRAIN_DIR>\training\v05_holdout_tasks.jsonl `
  --endpoint http://127.0.0.1:8080/completion --prism <TRAIN_DIR>\prism-v041.exe `
  --lib-dir <TRAIN_DIR>\stdlib --grammar-file <TRAIN_DIR>\release\prism_v0.4.gbnf `
  --out <TRAIN_DIR>\logs\judge-v05-c1500-fixed-t0.json --temperature 0.0 `
  --repeat-penalty 1.08 --repair-attempts 2 --n-predict 3200 --diag-mode off

# RFT pilot (server start-7b-v7-c1500-rft.cmd: --parallel 4 --ctx-size 16384)
<TRAIN_DIR>\venv\Scripts\python.exe -u <TRAIN_DIR>\training\rft_generate.py `
  --tasks <TRAIN_DIR>\training\rft\rft_repair_pilot_tasks.jsonl `
  --prism <TRAIN_DIR>\prism-v05.exe --lib-dir <TRAIN_DIR>\stdlib `
  --grammar-file <TRAIN_DIR>\release\prism_v0.4.gbnf --tokenizer <...\tokenizer.json> `
  --n 8 --temperature 0.45 --top-p 0.9 --n-predict 1400 --repair-attempts 2 `
  --repair-error-codes E_CHECK,E_TEST,E_REPORT_MISSING --request-mode parallel --concurrency 4

# Think pilot (same server)
...\python.exe -u <TRAIN_DIR>\training\think_pilot.py --tasks <...\rft_repair_pilot_tasks.jsonl> `
  --prism <TRAIN_DIR>\prism-v05.exe --lib-dir <TRAIN_DIR>\stdlib `
  --grammar-file <TRAIN_DIR>\release\prism_v0.4.gbnf --tokenizer <...\tokenizer.json> `
  --n 8 --temperature 0.45 --top-p 0.9 --plan-max-tokens 200 --module-max-tokens 1400
```

### 12.3 Glossary
- **LEL** — Library Embedding Layer (`(use ...)`), **GBNF** — llama.cpp grammar.
- **E_CHECK/E_TEST/E_HIDDEN_TEST/E_REPORT_MISSING/E_DEGENERATE** — RFT judge codes;
  **fixed harness** — after the sanitizer and `--test-threads=1`; **legacy harness** — before it.
- **RFT** — rejection-sampling fine-tuning (selecting candidates that passed `rft_judge`);
  **RLVR** — RL with verifiable reward; **Think** — two-phase plan → module.
