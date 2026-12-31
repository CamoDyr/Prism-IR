# Spectrum v1.0 Training and Evaluation Report (S&W:GB Profile)

Date: 2026-12-31 · Product version: **v1.0.0** · Branch: `v1.0-dev`

This report characterizes the Spectrum v1.0 checkpoints evaluated against **PrismBench v1.0**
for the **S&W:GB (Static & Witnessed: Guaranteed Bounds)** profile. Detailed dataset/QLoRA
recipes for these checkpoints are not duplicated in this repository; the numbers below are
measured from the released model files and are reproducible from the benchmark artifacts in
[`benchmarks/prismbench_v1/`](../benchmarks/prismbench_v1/).

## 1. Model lineup

| Role | Release name | GGUF file | Parameters | Profile | Quantization |
|---|---|---|---|---:|---|
| Student | Spectrum UV-A S&W:GB 3B | `student-Q4_K_M.gguf` | 4,169,800,704 (~4.17B, 4B-class) | `sw-gb` | Q4_K_M |
| Student | Spectrum UV-A S&W:GB 3B | `student-Q8_0.gguf` | 4,169,800,704 (~4.17B, 4B-class) | `sw-gb` | Q8_0 |
| Teacher | Spectrum UV S&W:GB (WoU) 32B | `teacher-Q4_K_M.gguf` | 32B class | `sw-gb` | Q4_K_M |

The short `3B` / `32B` labels follow the release names; the student architecture actually
carries ~4.17B parameters (4B-class). All three files were served with `llama-server`
(1.3.0-dev, CUDA) on one RTX 3090 24 GB with `temperature=0.0`, `top_k=1`, `seed=42`,
`enable_thinking=false`, `cache_prompt=false` and `max_tokens=1024`.

## 2. Evaluation protocol (PrismBench v1.0)

- **Task set:** 120 unseen tasks, four categories of 30: `sw_gb_base` (contracts, bytes,
  ring buffers), `sw_gb_compositional` (grokking probe: imports + `map -> filter -> fold` +
  bounded stack), `v10_files_taint` (file I/O + taint isolation), and `repair_1step`
  (intentionally broken modules shipped with their real `prism check --diag-mode compact`
  diagnostic). Split: 85 `sw-gb` + 35 `v10` tasks; max token-set Jaccard against
  training/eval corpora is 0.2667; manifest SHA-256 of `tasks.jsonl`:
  `8ba936ea44e9cd559b5520bd5a680084eda7f24cba78794e400f954c7cc37d9b`.
- **Strict comment-free GBNF:** the benchmark runner strips comment rules from `ws`/`ws1`
  and forbids comments in the prompt. The emitted GBNF comment rule is not end-of-line
  anchored in llama.cpp's grammar engine and can accept structurally unbalanced programs
  whose unmatched `)` lives inside a comment; Prism's lexer correctly treats `;` as
  end-of-line, so emitted GBNF validation would overstate valid syntax.
- **Hidden examples:** each candidate has hidden `(example ...)` clauses injected before
  validation, so passing requires generalizing beyond the prompt's examples and keeping
  the exact declared signatures.
- **Verification pipeline:** `prism check --profile ... --lib-dir stdlib --diag-mode compact`
  -> `prism build --profile ... --target rust-nostd|rust` -> `rustc --edition 2021 --test -D warnings`
  (plus `--crate-type lib -D warnings` for `sw-gb` library builds) -> test binaries run with
  `--test-threads=1`.
- **Metrics:** `Syntax / GBNF Valid` counts candidates whose `prism check` result has no
  lexer/parser/syntax error; `Clean Pass@1` is a first-attempt pass through hidden tests;
  `Pass@1 + 1-Step Repair` allows one repair request with the compact diagnostic for failed
  generation tasks. For `repair_1step` tasks the prompt already contains the broken module
  and its diagnostic, so the single response is the one-step repair result and
  `clean_pass` equals `final_pass` for that category.

## 3. Results

### 3.1 Overall (PrismBench v1.0, 120 tasks)

| Model | Syntax / GBNF Valid | Clean Pass@1 | Pass@1 + 1-Step Repair | tok/s mean / median |
|---|---:|---:|---:|---:|
| Student 3B Q4_K_M | 61.67% | 19.17% | 20.00% | 131.20 / 132.06 |
| Student 3B Q8_0 | 88.33% | 26.67% | 26.67% | 95.04 / 95.50 |
| Teacher 32B Q4_K_M | 96.67% | 52.50% | 58.33% | 34.84 / 34.91 |

### 3.2 By category (Clean Pass@1 / Pass@1 + 1-Step Repair; n = 30 each)

| Category | 3B Q4_K_M | 3B Q8_0 | 32B Q4_K_M |
|---|---:|---:|---:|
| `sw_gb_base` | 6.67% / 10.00% | 33.33% / 33.33% | 50.00% / 56.67% |
| `sw_gb_compositional` | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 3.33% |
| `v10_files_taint` | 0.00% / 0.00% | 0.00% / 0.00% | 66.67% / 80.00% |
| `repair_1step` | 70.00% / 70.00% | 73.33% / 73.33% | 93.33% / 93.33% |

### 3.3 What the numbers mean

- **One-step repair is the strongest capability.** Given a broken module and the real
  compact `prism check` diagnostic, the models repair 70.0% (Q4), 73.3% (Q8) and 93.3%
  (32B) of tasks in a single response. On generation tasks, repair adds +5.83 pp for 32B
  (52.50% -> 58.33%), +0.83 pp for Q4 (19.17% -> 20.00%) and 0 pp for Q8 (26.67% ->
  26.67%); the teacher's gain comes mainly from `v10_files_taint` (66.67% -> 80.00%) and
  `sw_gb_base` (50.00% -> 56.67%).
- **Grokking: negative result.** No model solves any `sw_gb_compositional` task on the
  first attempt (0.00% clean for all three). The teacher's one repair attempt lifts this
  only to 3.33% (1/30). Compared with base `sw-gb`, the compositional gap is -50.0 pp for
  32B, -33.3 pp for Q8_0 and -6.7 pp for Q4_K_M (clean pass). There is no evidence of
  transfer to unseen import + `map -> filter -> fold` + bounded-stack compositions.
- **Quantization changes the student materially.** Q8_0 is far more syntactically reliable
  (88.33% vs 61.67% valid) and more accurate (26.67% vs 19.17% clean), while Q4_K_M is
  faster (131.20 vs 95.04 tok/s mean). Greedy decoding at `temperature=0` occasionally
  stalls on whitespace under GBNF until `max_tokens`, which lowers both syntax validity and
  measured throughput.
- **Teacher still misses composition.** The 32B model is strong on `sw-gb` base (50.00%)
  and `v10` files/taint (66.67%) but fails nearly all compositional cases, mostly with
  `E_LITERAL` (out-of-range i64 bounds), `E_TYPE` (missing `to-i64` / mismatched types) and
  occasional array/signature errors.

## 4. Step-by-step composition with `prism-mcp` v1.0.0

`prism-mcp.exe` v1.0.0 exposes `prism_run`, `prism_inspect_map`, `prism_exec_tool`,
`prism_shell_step` and `prism_undo`. Because `prism_shell_step` keeps one persistent
`ShellSession` per MCP connection, an agent can compose a multi-function module incrementally:

1. Write or update a function in the sandbox with `prism_shell_step`
   (`(step (write-file "module.prism" ...))`).
2. Validate it with `prism_run(code, target="rust-nostd", profile="sw-gb")` or
   `(step (run-ir ...))`, reading the compact diagnostic and `repair_rules` on failure.
3. Fix and re-validate one function at a time; then assemble the validated functions into a
   multi-function module and run the full pipeline again.

This keeps each model turn small and gives precise, localized feedback instead of forcing a
single-shot multi-function program. `prism_undo` / `(step (undo-session))` roll back failed
edits, and `prism_exec_tool` remains disabled unless an external allowlist config is passed.
See [`docs/OPENCODE_MCP.md`](OPENCODE_MCP.md).

## 5. Artifacts and reproduction

- `benchmarks/prismbench_v1/tasks.jsonl` — 120 tasks (sha256
  `8ba936ea44e9cd559b5520bd5a680084eda7f24cba78794e400f954c7cc37d9b`);
  `tasks_manifest.json` — manifest and Jaccard summary.
- `benchmarks/prismbench_v1/PrismBench_v1_results.json` — combined results;
  `benchmarks/prismbench_v1/results/*.json` — per-model results.
- `scripts/prismbench_v1_generate.py` — task/reference/hidden-test generator (also verifies
  every reference through the full pipeline).
- `scripts/prismbench_v1_runner.py` — `llama-server` runner with strict GBNF, hidden-example
  injection, 1-step repair and summary merging.
- `benchmarks/prismbench_v1/REPORT_full.md` — operational report (Russian) covering the
  cloud run, GBNF/comment issue, live OpenCode stand and MCP demo; test secrets redacted.

## 6. Limitations and honest notes

- The grokking result is **negative**: 0% clean compositional pass for every model and only
  3.33% after repair for the teacher.
- `repair_1step` scores are high because the diagnostic is provided in the prompt; they
  should not be read as standalone generation quality. The overall `Clean Pass@1` includes
  this category and is therefore sensitive to it.
- The `3B` release label understates the student architecture by parameter count (~4.17B,
  4B-class); compare models by file name and settings, not by label alone.
- Emitted GBNF grammars still contain the non-line-anchored comment rule; `sw-gb`/`v10`
  GBNF-constrained evaluation should use strict comment-free `ws`/`ws1` until that grammar
  rule is redesigned.
- On Windows, `prism-tools.json` requires an explicit `sandbox_wrapper` (or an
  administrator opt-out) before `prism_exec_tool`/shell `exec` can run; `prism shell` also
  protects `Cargo.toml` from writes.
