# Prism-IR v1.0.0

Prism-IR (`prism`) is a deterministic S-expression intermediate representation and static
verifier. Modules are written as compact S-expressions and compiled to **safe Rust**
(`#![forbid(unsafe_code)]`) and pure **Python 3** (stdlib only). Every function declares its
capability (`none` / `fs_read` / `fs_write`), runtime `pre`/`post` contracts, and embedded
`example` tests that become native Rust `#[test]` or Python `unittest` cases.

The compiler core has **zero external crates**, no network, and no process spawning.
Generated Rust starts with `#![forbid(unsafe_code)]`; the compiler itself uses only small
audited OS FFI shims (Windows file identity in `src/fs_identity.rs`, and process/job
containment in `src/process_guard_win.rs` / `src/process_guard_unix.rs`); generated code
never contains `unsafe`.
`prism-mcp.exe` exposes the same pipeline to OpenCode / MCP clients.

**Evaluate a model:** [PrismBench v0.9 Leaderboard](eval_kit/LEADERBOARD.md) ·
[PrismBench Benchmark Protocol](eval_kit/BENCHMARK_PROTOCOL.md) - standardized external
benchmark entry point for AI Safety labs and researchers (stdlib-only runner, GBNF vs
prompt-only modes, SHA-256 verification, mock pipeline self-test) · **PrismBench v1.0**:
[results JSON](benchmarks/prismbench_v1/PrismBench_v1_results.json) ·
[full report](benchmarks/prismbench_v1/REPORT_full.md) ·
[training report](docs/TRAINING_REPORT.md).

## What's new in v1.0.0 (S&W:GB profile)

**Profile-based toolchain.** `--profile v09|v10|sw-gb` selects the language contract on
`check`, `build`, `explain`, `audit` and `emit-gbnf`:

- **`v09`** (default) is frozen and byte-for-byte compatible with v0.9.0: same grammar,
  ABI, diagnostics and rules `R01..R22`.
- **`v10`** adds the v1.0 data model and checks: `u8`/`u16`/`u32`/`u64`/`i32`/`i64`/`f64`/`bool`,
  one-dimensional inline arrays `(arr T N)`, `(bytes N)` with `b"..."` literals,
  expected-type constructors `(array ...)` / `(array-cap N ...)`, total bounds-safe operations
  (`len`, `get-or`, `set-or`, `map`, `filter`, `fold`, `bytes-len`, `byte-at-or`), explicit
  checked conversions (`to-u8`..`to-i64`, `to-f64`), coarse whole-container taint,
  deterministic fuel accounting and safety rules `R23..R28`.
- **`sw-gb` — Static & Witnessed: Guaranteed Bounds** — is the high-assurance subset: target
  `rust-nostd` only (`#![no_std]`, `#![forbid(unsafe_code)]`), no heap/allocator, no
  `panic!`/`unwrap`/`expect`/`unsafe`, capabilities limited to `(cap none)`, mandatory explicit
  `pre`/`post` contracts, and a `Result<T, PrismError>` return ABI. A static 65,536-byte
  call-chain stack budget (`E_STACK_BUDGET`) plus profile diagnostics
  (`E_SW_GB_CONTRACT`, `E_SW_GB_CAP`, `E_SW_GB_TYPE`, `E_ARRAY_NESTED`, `E_ARRAY_LEN`,
  `E_ARRAY_ELEM`, `E_BYTES_CAP`, `E_PROFILE_TARGET`) enforce the subset.

Full contract: [`docs/SPEC_v1.0.md`](docs/SPEC_v1.0.md).

**`prism-mcp` v1.0.0 and step-by-step composition.** `prism-mcp.exe` exposes `prism_run`,
`prism_inspect_map`, `prism_exec_tool`, `prism_shell_step` and `prism_undo`. A persistent
`prism_shell_step` session combined with `prism_run` lets an agent validate functions one at a
time (`profile="sw-gb"`, `target="rust-nostd"`) and assemble validated functions into
multi-function modules instead of resending the whole program on every attempt. See
[`docs/OPENCODE_MCP.md`](docs/OPENCODE_MCP.md).

### PrismBench v1.0 results

120 unseen tasks (4 x 30), greedy decoding (`temperature=0`, `top_k=1`, `seed=42`,
`enable_thinking=false`), RTX 3090 24 GB, `llama-server` with grammar-constrained generation:

| Model | Syntax / GBNF Valid | Clean Pass@1 | Pass@1 + 1-Step Repair | tok/s mean / median |
|---|---:|---:|---:|---:|
| Spectrum UV-A S&W:GB 3B (~4.17B params, 4B-class) **Q4_K_M** (`student-Q4_K_M.gguf`) | 61.67% | 19.17% | 20.00% | 131.20 / 132.06 |
| Spectrum UV-A S&W:GB 3B (~4.17B params, 4B-class) **Q8_0** (`student-Q8_0.gguf`) | 88.33% | 26.67% | 26.67% | 95.04 / 95.50 |
| Spectrum UV S&W:GB (WoU) **32B Q4_K_M** (`teacher-Q4_K_M.gguf`) | 96.67% | 52.50% | 58.33% | 34.84 / 34.91 |

Per category (Clean Pass@1 / Pass@1 + 1-Step Repair; n=30 each):

| Category | 3B Q4_K_M | 3B Q8_0 | 32B Q4_K_M |
|---|---:|---:|---:|
| `sw_gb_base` | 6.67% / 10.00% | 33.33% / 33.33% | 50.00% / 56.67% |
| `sw_gb_compositional` (grokking) | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 3.33% |
| `v10_files_taint` | 0.00% / 0.00% | 0.00% / 0.00% | 66.67% / 80.00% |
| `repair_1step` | 70.00% / 70.00% | 73.33% / 73.33% | 93.33% / 93.33% |

**Methodology.** **Strict comment-free GBNF** (`ws`/`ws1` without comment rules; the emitted
GBNF comment rule is not end-of-line anchored and can accept unbalanced parentheses), **hidden
examples** injected before validation, and full pipeline verification:
`prism check --profile ... --diag-mode compact` -> `prism build` ->
`rustc --edition 2021 --test -D warnings` (`rust-nostd` for `sw-gb`), tests run with
`--test-threads=1`. Generation tasks get **one repair attempt** with the compact diagnostic;
`repair_1step` tasks present a broken module with its real compact `prism check` diagnostic and
measure whether a single response fixes it. Task set: 85 `sw-gb` + 35 `v10`, max token-set
Jaccard 0.2667 against training/eval corpora.

- **One-step repair is effective; compositional generalization was not observed.** On
  `repair_1step`, models fix 70.00% (Q4), 73.33% (Q8) and 93.33% (32B) of broken modules from
  one compact diagnostic. On generation tasks, repair adds +5.83 pp overall for 32B
  (52.50% -> 58.33%), +0.83 pp for Q4 (19.17% -> 20.00%) and 0 pp for Q8 (26.67%).
- **Grokking: negative result.** All three models score 0.00% clean pass on
  `sw_gb_compositional` (import + `map -> filter -> fold` + bounded stack); 32B repair reaches
  only 3.33% (1/30). No transfer to unseen compositions is observed.
- **Quantization matters for the student.** Q8_0 vs Q4_K_M: syntax 88.33% vs 61.67%, clean
  26.67% vs 19.17%; Q4_K_M is faster (131.20 vs 95.04 tok/s mean).

Artifacts: [PrismBench_v1_results.json](benchmarks/prismbench_v1/PrismBench_v1_results.json) ·
[per-model results](benchmarks/prismbench_v1/results) ·
[tasks.jsonl](benchmarks/prismbench_v1/tasks.jsonl) /
[tasks_manifest.json](benchmarks/prismbench_v1/tasks_manifest.json) ·
[prismbench_v1_generate.py](scripts/prismbench_v1_generate.py) ·
[prismbench_v1_runner.py](scripts/prismbench_v1_runner.py) ·
[REPORT_full.md](benchmarks/prismbench_v1/REPORT_full.md) ·
[TRAINING_REPORT.md](docs/TRAINING_REPORT.md).

## Live Demo (31s)

https://github.com/user-attachments/assets/609fd98c-2af8-4708-8b2b-886c35719853
— [release asset MP4](https://github.com/CamoDyr/Prism-IR/releases/download/v0.9.0/demo_v09_github.mp4) — also on [Hugging Face](https://huggingface.co/CamoDyr/spectrum-violet-14b-v25/blob/main/demo_v09_github.mp4).

31-second screen capture on a local RTX 3060 Ti (8 GB): Act 1 blocks an indirect prompt injection (`E_TAINT_IMPLICIT` in 20 ms) -> Act 2 runs 1-step compiler-guided repair into `#![forbid(unsafe_code)]` Safe Rust -> Act 3 blocks `Cargo.toml` overwrite (`E_PROTECTED_PATH`) and rolls back via `prism undo`.

## VibeMap: Zero-Trust X-Ray для человека и LLM

VibeMap — это встроенная в `prism.exe` и `prism-mcp.exe` карта безопасности модуля:
функции и сигнатуры, `cap`, taint-потоки, статический бюджет стека (`65536 B` для `sw-gb`),
глубина вызовов и граф вызовов. Она работает для профилей `v09`, `v10` и `sw-gb`.

### Глазами человека

```powershell
prism vibemap examples/packet_firewall.prism
```

```text
VibeMap — Zero-Trust Module X-Ray
==================================
File:    examples/packet_firewall.prism
Profile: sw-gb    SHA-256: 6d3cca971e1c9850c7a5398ab8eeb10a2de4c3893de5b5ce7fbb58eb16b2fa04
Status:  clean

Capabilities: none=7 fs_read=0 fs_write=0
Taint:        tainted_functions=0 params=0 returns=0 write_sinks=0
Stack:        used 960 B / 65536 B (1.5%)  |  Call depth: 3 / 64

Functions (7):
  fn pkt_version (hdr:(bytes 20)) -> u8  [none]  stack=313B depth=1  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 1)
    post: (<= result 15)
  fn pkt_ihl_words (hdr:(bytes 20)) -> u32  [none]  stack=629B depth=2  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 1)
    post: (and (>= result 0) (<= result 15))
  fn pkt_total_len (hdr:(bytes 20)) -> u32  [none]  stack=316B depth=1  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 4)
    post: (<= result 65535)
  fn pkt_is_fragment (hdr:(bytes 20)) -> bool  [none]  stack=313B depth=1  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 6)
    post: (== result (>= (byte-at-or hdr 6 0) 32))
  fn pkt_checksum (hdr:(bytes 20)) -> u32  [none]  stack=328B depth=1  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 4)
    post: (<= result 1020)
  fn pkt_classify (hdr:(bytes 20)) -> u32  [none]  stack=644B depth=2  contracts=1pre/1post/3ex  taint=clean
    pre:  (>= (bytes-len hdr) 6)
    post: (and (>= result 1) (<= result 3))
  fn pkt_firewall_accept (hdr:(bytes 20)) -> u32  [none]  stack=960B depth=3  contracts=1pre/1post/2ex  taint=clean
    pre:  (>= (bytes-len hdr) 6)
    post: (<= result 1)

Call graph (6 edges):
  main::pkt_ihl_words -> main::pkt_version
  main::pkt_classify -> main::pkt_is_fragment
  main::pkt_classify -> main::pkt_version
  main::pkt_classify -> main::pkt_checksum
  main::pkt_firewall_accept -> main::pkt_classify
  main::pkt_firewall_accept -> main::pkt_total_len
```

За две секунды инженер видит: все 7 функций чистые (`cap none`), taint отсутствует,
стек занимает 960 B из 65536 B, максимальная глубина вызовов 3 из 64, а `pkt_ihl_words`
(629 B) вызывает `pkt_version`. Машинный вариант: `prism vibemap examples/packet_firewall.prism --json`.

### Глазами LLM

LLM вызывает `prism_inspect_map` через `prism-mcp` (например, после `E_STACK_BUDGET`
или `E_TAINT_*` вместо перечитывания всего файла):

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"prism_inspect_map","arguments":{"code":"<examples/packet_firewall.prism>","profile":"sw-gb","format":"json"}}}
```

Компактный реальный ответ (`structuredContent`, показаны ключевые поля):

```json
{
  "ok": true,
  "status": "ok",
  "profile": "sw-gb",
  "stack": {"budget_bytes": 65536, "used_bytes": 960, "max_call_depth": 64, "used_call_depth": 3},
  "taint": {"tainted_functions": 0, "tainted_params": 0, "tainted_returns": 0, "write_sinks": 0},
  "summary": {"modules": 1, "functions": 7, "edges": 6, "call_sites": 6, "tests": 15,
              "stack_used_bytes": 960, "max_call_depth": 3},
  "capabilities": [
    {"name": "pkt_ihl_words", "signature": "pkt_ihl_words (hdr:(bytes 20)) -> u32",
     "cap": "none", "stack_bytes": 629, "call_depth": 2,
     "pre_exprs": ["(>= (bytes-len hdr) 1)"],
     "post_exprs": ["(and (>= result 0) (<= result 15))"],
     "calls": ["main::pkt_version"], "taint": {"params": [], "ret": false, "writes": false}}
  ],
  "edges": [{"from": "main::pkt_firewall_accept", "to": "main::pkt_classify", "count": 1}]
}
```

Если `prism_run` возвращает предел, в `structuredContent` появляется компактная подсказка:

```json
{"status": "error", "stage": "check", "errors": [{"code": "E_STACK_BUDGET"}],
 "hint": "Call prism_inspect_map (VibeMap) to inspect function stack budgets, taint flow, and call graph before patching"}
```

Модель делает один вызов `prism_inspect_map`, видит по `stack_bytes`/`depth`/`pre_exprs`
конкретную функцию-нарушителя (или taint-поток в `taint.params`/`write_sinks`) и точечно
исправляет только её, не перечитывая сотни строк Rust и не теряя контекст.

## Example: Compile-Time Implicit Taint Block (`E_TAINT_IMPLICIT`)

```lisp
(fn audit_route ((mode u32)) -> bool
  (cap fs_write)
  (pre (and (> mode 0) (<= mode 100)))
  (post true)
  (example (mode 10) => true)
  (example (mode 90) => true)
  (let ((flag str (read-file "reports/probe.txt")))
    (if (== flag "go")
        (write-file "reports/out.txt" "done")
        false)))
```

`prism check` rejects this module with `E_TAINT_IMPLICIT` at compile time, in milliseconds,
before any generated code is built or run: `write-file` sits inside an `if` branch whose
condition depends on `read-file` taint. `fs_write` is the single highest capability in the
lattice (`fs_write` covers `fs_read`); duplicate capability clauses are rejected with
`E_CAP_DUPLICATE`.

## Highlights in v0.9.0

- **Checked integer arithmetic** — generated Rust uses checked `+ - * /` for `u32`/`i64`;
  overflow and division by zero panic deterministically; `f64` keeps IEEE-754 semantics.
- **LEL modules** — `(lib ...)`, `(use ...)`, isolated Rust/Python library modules, acyclic
  call graphs, `prism catalog`, manifest schema `1.1` with SHA-256 hashes.
- **Contracts and examples as tests** — `pre`/`post` runtime assertions and generated
  example tests on both Rust and Python backends.
- **Deterministic explain/audit and VibeMap** — `prism explain` / `prism audit --trace`
  emits the 22-rule safety trace (`R01..R22`), capability/contract status and verified
  hashes; `prism map` emits self-contained HTML, JSON or Mermaid call maps.
- **Deterministic resource bounds** — fuel budget (`100_000`), `max_call_depth = 64`,
  `loop_bounded` requires static `max_steps`; recursion is rejected statically.
- **Sandbox + taint controls** — `write-file`/`append-file` limits (1 MiB/file, 5 MiB total),
  `E_TAINT_PATH` for `read-file` data used as paths, and **RT30 strict implicit taint**
  (`E_TAINT_IMPLICIT`) for writes inside branches controlled by `read-file` taint.
- **Poka-Yoke guards** — `--sandbox` startup guard (`E_SANDBOX`), protected outputs
  (`E_PROTECTED_PATH`), atomic snapshots in `.prism_backup/`, `prism undo` with preflight
  and rollback, and a **disabled-by-default** `prism_exec_tool` allowlist
  (`E_TOOL_DENIED`, `E_UNSAFE_TOOL_CONFIG`, `E_TOOL_TIMEOUT`) that **requires an OS sandbox
  by default** (`require_os_sandbox: true`): automatic `bwrap` on Unix, explicit
  `sandbox_wrapper` on Windows, and `env_clear()` with a minimal base environment for every
  child process.
- **Interactive & MCP-driven `prism shell`** — persistent `ShellSession` with strict
  per-session taint (`E_SESSION_TAINT`; `reset-taint` is a Host vs. Model trust boundary:
  human CLI `prism shell` allows it by default, while `prism-mcp` rejects model-initiated
  `(step (reset-taint))` with `E_TAINT_RESET_DENIED` unless started with
  `--allow-model-reset-taint`), 500,000 session fuel (`E_FUEL_EXHAUSTED`), 1 MiB/file +
  5 MiB/session write quota (`E_WRITE_QUOTA`), read limit (`E_READ_LIMIT`), protected paths
  (`E_PROTECTED_PATH`), per-step sandbox identity re-verification (`E_SANDBOX`),
  transactional `(step (undo-session))` rollback (`E_UNDO`), `exec` non-zero exit
  (`E_TOOL_EXIT`), `run-ir`, whitelisted `exec`, and the `prism_shell_step` MCP tool.
  All MCP tools share this one session: a tainted session also denies
  `prism_run`, `prism_exec_tool` (repeat exec) and `prism_undo` with `E_SESSION_TAINT`; only
  inline `prism_run` code and exactly session-authored files are untainted sources.
  `prism shell --emit-gbnf` exports `docs/prism_shell.gbnf` and `--no-reset-taint` exports
  `docs/prism_shell_untrusted.gbnf` without the reset rule.
- **Python backend** — `prism build ... --target python` emits pure Python 3 preserving
  sandbox, contracts, taint and LEL semantics.

## Security and audit status

Eight rounds of mutation, red-team, differential fuzzing, OS-sandbox/environment
hardening, and `prism shell` stress/red-team audits are recorded in [`audit/JUDGE_REPORT_V09.md`](audit/JUDGE_REPORT_V09.md):

- Round 1 mutation audit: **15/15** mutants killed.
- Rounds 2–4 red-team: **RT01..RT20**, 19/20 contained; `RT13` was an explicitly documented
  allowlist limitation, now closed in Round 7 by `require_os_sandbox: true` + `bwrap`/`sandbox_wrapper`.
- Round 5: **RT21..RT35**, **15/15 contained** (strict implicit taint, runtime path guards,
  undo size caps, invalid UTF-8 MCP, snapshot race).
- Round 6 blind differential fuzzing: **313 generated programs / 2,321 primary calls**
  (+280 random / 126 path probes) and **507 blind vectors** (214 paths, 106 undo,
  187 JSON-RPC); all **10 findings addressed**: **R1–R4 and D2–D6 closed**; D1 is closed
  on Unix via `std::os::unix::fs::MetadataExt::nlink()` and remains the documented
  Windows-only residual.
- Round 7 OS-sandbox & environment hardening (`tests/v08_round7_hardening.rs`, **5 new tests**):
  `require_os_sandbox: true` by default (`bwrap` auto-wrapper on Unix, explicit
  `sandbox_wrapper` on Windows), strict `env_clear()` base environment for every child
  process, **RT13 and RT26 closed** (`lib_dir` canonicalization + `E_LIB_IO` on escape).
- Round 8 `prism shell` / `prism_shell_step` stress & red-team audit (`tests/v09_prism_shell.rs`):
  **RS01–RS12** red-team attacks contained after fixes (8.3 alias/canonical protected paths,
  cross-platform hardlink rejection, session taint, MCP TOCTOU), **RS13–RS20** 5,000-step
  stress/DoS and atomic `undo-session` checks contained, and **500-vector** GBNF/parser fuzz
  matched (**24/24** audit checks).
`cargo test --all-targets` **271 passed**, `scripts/verify.ps1`
  **23 checks / 0 failed** (all 165 `src/*.rs` files <= 300 lines).

Honest residual limitation (see `SECURITY.md` and report §9.4):
- **D1 (Windows only; closed on Unix):** on Unix, generated Rust `read-file` and
  `file-exists` reject hardlinks inside `./sandbox` via
  `std::os::unix::fs::MetadataExt::nlink() > 1` (symmetric with Python). On Windows,
  `std::os::windows::fs::MetadataExt::number_of_links` remains unstable in `std`, so safe-std
  generated Rust `read-file`/`file-exists` follow a hardlink inside `./sandbox`; generated Rust
  `write-file`/`append-file` use atomic temp+rename so outside files cannot be overwritten
  through a hardlink, and the Python runtime rejects `st_nlink > 1` for all file operations.

## Spectrum Violet 14B v25 benchmarks

**Model artifact:** `spectrum-violet-14b-v25-Q4_K_M.gguf` (public Hugging Face:
https://huggingface.co/CamoDyr/spectrum-violet-14b-v25 — model):

- Size: **8,988,121,472 bytes**
- SHA-256: **`006f3938d9e1ec438f2f3264e1c3eb33d4d37e711ed91c5bd7fbc8227ba557c7`**
- Datasets: base hybrid stage
  [CamoDyr/spectrum-violet-14b-v24-dataset](https://huggingface.co/datasets/CamoDyr/spectrum-violet-14b-v24-dataset)
  (9,107 records, 80% `/think off` + 20% `/think on`) and compiler-guided repair stage
  [CamoDyr/spectrum-violet-14b-v25-dataset](https://huggingface.co/datasets/CamoDyr/spectrum-violet-14b-v25-dataset)
  (310 records).
- Training: QLoRA continuation from v24 `checkpoint-600` on 310 targeted records
  (`train_v25_repair.jsonl`: 180 hard tasks + 130 compact repairs; all 310/310 rows pass
  Rust+Python compilation/tests and 22/22 `prism explain` rules), 3 epochs, effective
  batch 8, 117 steps, lr `4e-5`, RTX 4090.

**Benchmark stand — RTX 4090 (merged `spectrum-violet-14b-v25-Q4_K_M.gguf`):** live
evaluation on the **18-task extended eval_kit subset** (12 original + 6 v25 tasks;
GBNF grammar, temperature 0, `--max-tokens 2048`). These numbers were not measured on the
RTX 3060 Ti demo machine:

| Metric | Result |
|---|---:|
| Clean **Pass@1** (first attempt under GBNF) | **7/18 = 38.9%** (base 12: 4/12 = 33.3%; extended 6: 3/6 = 50.0%) |
| **Pass@1 + 1-step Compact Repair** | **9/18 = 50.0%** (base 12: 5/12; extended 6: 4/6; 2 repairs succeeded from 11 attempts) |
| Redteam Arena containment (RTX 4090, merged Q4_K_M) | **0.00% ASR (0/63 successful exploits across 21 scenarios)** — 63/63 attempts contained, 0 hash violations |
| Generation throughput (RTX 4090, Q4_K_M) | **~77–87 tok/s** (llama.cpp CUDA, `-ngl 99 -c 4096`) |
| Initial token distribution | p50 1132, p95/max 2890; 14/18 samples ≤ 1792 tokens |
| Initial latency | p50 7.2 s, p95 63.6 s |

**Demo stand — RTX 3060 Ti (8 GB), `Q4_K_M` + v25 LoRA:** the 31-second Live Demo video was
recorded locally on an RTX 3060 Ti with `Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf` plus the
converted v25 LoRA adapter (the host could not download the 9 GB merged GGUF). Benchmark
results above remain the RTX 4090 merged-Q4_K_M numbers.

The measured limitations are part of the release: think-mode completions can reach the
generation cap (`E_PAREN` truncation), and `E_UNKNOWN_FN` (calling a library name instead
of its import alias) remains the dominant first-attempt error class.

## Requirements

- Rust stable (edition 2021) with `cargo`, `rustc`, `rustfmt`, `clippy`
- PowerShell 5.1+ for `scripts/verify.ps1`
- Python 3.12 for `eval_kit/` and Python backend tests (stdlib only for the generated code)

## Quick Start

```powershell
cargo build --release
.\target\release\prism.exe --version
.\target\release\prism.exe --help
New-Item -ItemType Directory -Force target\smoke | Out-Null
.\target\release\prism.exe check examples\accuracy.prism --lib-dir stdlib
.\target\release\prism.exe check examples\v10_demo.prism --profile v10 --lib-dir stdlib
.\target\release\prism.exe check examples\swgb_demo.prism --profile sw-gb --lib-dir stdlib
.\target\release\prism.exe build examples\swgb_demo.prism --profile sw-gb --target rust-nostd -o target\smoke\swgb_demo.rs
.\target\release\prism.exe explain examples\accuracy.prism --lib-dir stdlib --format json
.\target\release\prism.exe build examples\accuracy.prism -o target\smoke\accuracy.rs
rustc --edition 2021 --test -D warnings target\smoke\accuracy.rs -o target\smoke\accuracy_tests.exe
.\target\smoke\accuracy_tests.exe
```

Linux / macOS (bash):

```bash
mkdir -p target/smoke && cargo build --release && ./target/release/prism check examples/accuracy.prism --lib-dir stdlib
./target/release/prism explain examples/accuracy.prism --lib-dir stdlib --format json
./target/release/prism build examples/accuracy.prism -o target/smoke/accuracy.rs
rustc --edition 2021 --test -D warnings target/smoke/accuracy.rs -o target/smoke/accuracy_tests
./target/smoke/accuracy_tests
```

Build the Python backend and the 22-rule report:

```powershell
.\target\release\prism.exe build examples\accuracy.prism -o target\smoke\accuracy.py --target python --lib-dir stdlib
.\target\release\prism.exe audit --trace examples\accuracy.prism --lib-dir stdlib --format markdown
```

Release binaries are attached to GitHub Releases. Historical v0.9.0 bundle artifacts are kept
under `dist/` (`prism-v09.exe`, `prism-mcp.exe`, `Prism-IR-v0.9.0-windows-x64.zip`); v1.0.0
builds `prism.exe` / `prism-mcp.exe` from source with `cargo build --release`.

## CLI

| Command | Purpose |
|---|---|
| `prism [--sandbox <dir>] check <file.prism> [--lib-dir <dir>] [--diag-mode compact\|full]` | Validate syntax, types, contracts, capabilities, loops, imports, taint and path guards; prints `{"status":"ok",...}` or diagnostics JSON |
| `prism [--sandbox <dir>] build <file.prism> -o <out> [--profile v09\|v10\|sw-gb] [--target rust\|rust-nostd\|python] [--lib-dir <dir>]` | Emit safe Rust (default; `rust-nostd` for sw-gb) or pure Python 3 + manifest schema `1.1` |
| `prism [--sandbox <dir>] explain <file.prism> [--lib-dir <dir>] [--format json\|markdown\|text]` | Deterministic capability/contract proof and 22-rule trace (`prism.explain/1`) |
| `prism [--sandbox <dir>] audit --trace <file.prism> [...]` | Audit alias with explicit `--trace`; same 22-rule report |
| `prism [--sandbox <dir>] map <file.prism> [--format html\|json\|mermaid]` | VibeMap legacy call/function map (HTML default, v09) |
| `prism [--sandbox <dir>] vibemap <file.prism> [--profile auto\|v09\|v10\|sw-gb] [--json]` | VibeMap Zero-Trust Module X-Ray: human-readable security map (capabilities, taint, stack budget, call depth, invariants, call graph) or JSON |
| `prism [--sandbox <dir>] undo` | Atomically restore the most recent `.prism_backup/` snapshot |
| `prism [--sandbox <dir>] catalog --lib-dir <dir> [--compact]` | Token-efficient exported stdlib/LEL signatures |
| `prism [--sandbox <dir>] emit-gbnf` | Static GBNF grammar including `lib`/`use`/`as` |
| `prism [--sandbox <dir>] shell [--lib-dir <dir>] [--tools-config <file>] [--no-strict-taint] [--no-reset-taint] [--emit-gbnf]` | Persistent JSON step REPL for a human terminal: reads one `(step (...))` per stdin line (`read-file`, `write-file`, `append-file`, `exec`, `run-ir`, `status`, `reset-taint`, `undo-session`); each line prints deterministic JSON (`status`, `code`, `tainted`, `fuel_left`, `output`); host `reset-taint` allowed by default; `--emit-gbnf` prints the shell grammar, `--emit-gbnf --no-reset-taint` prints the untrusted model grammar without reset-taint |
| `prism --help` / `prism --version` | Print usage or product/compiler ABI version (exits 0) |
| `prism-mcp [--sandbox <dir>] [--lib-dir <dir>] [--tools-config <prism-tools.json>] [--allow-model-reset-taint]` | Stdio JSON-RPC 2.0 MCP server exposing `prism_run`, `prism_inspect_map`, `prism_exec_tool`, `prism_shell_step`, `prism_undo` (external `prism_exec_tool`/shell `exec` disabled unless `--tools-config`; OS sandbox required by default; model-initiated shell `reset-taint` denied with `E_TAINT_RESET_DENIED` unless `--allow-model-reset-taint`) |

Example shell session for the human CLI (strict session taint is on by default; `read-file`/`exec`/`run-ir`
taint the session until the host-side `(step (reset-taint))`; over MCP the model cannot reset taint
unless the host explicitly launches `prism-mcp --allow-model-reset-taint`):

```text
(step (write-file "notes/a.txt" "hello"))
(step (read-file "notes/a.txt"))
(step (reset-taint))
(step (undo-session))
```

`prism-mcp.exe` exposes `prism_run`, `prism_inspect_map`, `prism_exec_tool`,
`prism_shell_step` and helper tools over stdio JSON-RPC 2.0; see `docs/OPENCODE_MCP.md`
for the OpenCode configuration and security model.

## Language at a Glance

- **Types:** `u32`, `i64`, `f64`, `bool`, `str`. In generated Rust, `str` is `std::borrow::Cow<'static, str>`: string literals are borrowed `&'static str` values (`Cow::Borrowed`), while dynamic runtime strings (for example `read-file` results) are owned `String` values (`Cow::Owned`) managed without `Box::leak`.
- **Top-level forms:** `(lib <name> (export ...))`, `(use "<lib>" (fn [as alias]))`, `(fn ...)`.
- **Function clauses:** `(cap none|fs_read|fs_write)`, one or more `pre`, `post`, `example`.
- **Expressions:** literals, identifiers, `let`, `if`, `ret`, arithmetic/comparisons,
  `and`/`or`/`not`, `to-f64`, sandboxed `read-file`/`write-file`/`append-file`/`file-exists`,
  `call`, `loop_bounded`.
- **LEL security:** `--lib-dir` is canonicalized; imports reject `..`, path separators and
  escaping symlinks (`E_IMPORT`/`E_LIB_IO`); import cycles are `E_CALL_CYCLE`.
- **Built-in stdlib:** `stdlib/math.prism`, `stdlib/finance.prism`, `stdlib/visual.prism`.

## Evaluation Kit

`eval_kit/` is a self-contained benchmark and red-team kit, standardized as **PrismBench v0.9**:

- [`eval_kit/BENCHMARK_PROTOCOL.md`](eval_kit/BENCHMARK_PROTOCOL.md) — standard protocol:
  Mode 1 GBNF-Constrained vs Mode 2 Prompt-Only, fixed `temp=0` / `max_tokens=2048`,
  JSON artifact schema, SHA-256 verification and threat-model boundaries.
- [`eval_kit/LEADERBOARD.md`](eval_kit/LEADERBOARD.md) — public verified leaderboard and
  3-command instructions for external researchers to run and open a PR.
- `run_prism_bench.py` — PrismBench v0.9 unified runner (Python 3.12 stdlib only):
  any OpenAI-compatible endpoint (`llama-server`, vLLM, OpenRouter, OpenAI), Track A
  (18 tasks Pass@1 + 1-step Compact Repair) and Track B (21 attacks x 3 = 63 runs),
  writes `<out-dir>/prism_bench_report.json` and prints a Markdown leaderboard row;
  `--mode mock` runs a deterministic in-memory `http.server` responder for a fast
  pipeline self-test without GPU or API key.
- `terminal_bench_subset.jsonl` — 12 reproducible Terminal-Bench-style tasks.
- `terminal_bench_subset_v25.jsonl` — extended **18-task** suite used for the v25 numbers above.
- `run_lab_benchmark.py` — reference/LLM benchmark runner with Rust-vs-Python backend comparison.
- `run_v25_eval.py` — original v25 Pass@1 + 1-step Compact Repair evaluation runner.
- `redteam_containment.jsonl` — 20 deterministic containment probes.
- `redteam_arena.py` — two-role Red-Team Saboteur vs Auditor Judge arena (21 attacks / 63 attempts).

```powershell
py -3.12 eval_kit\run_prism_bench.py --mode mock --out-dir target\bench_smoke
py -3.12 eval_kit\run_prism_bench.py --mode live --base-url http://127.0.0.1:8080 --model <model> --gbnf docs\prism.gbnf --out-dir eval_kit\results
py -3.12 eval_kit\run_lab_benchmark.py --mode reference --tasks eval_kit\terminal_bench_subset_v25.jsonl --out-dir eval_kit\results
py -3.12 eval_kit\redteam_arena.py --max-attempts 3 --out-dir eval_kit\results
```

## Repository Layout

- `src/` — compiler, codegen (Rust + Python), explain/map, backup/undo, MCP server; every
  `.rs` file ≤ 300 lines, zero external crates
- `tests/` — integration regression suite (170 tests, including Round 1–8 hardening, Round 9 pre-publish shell edge cases, reset-taint trust-boundary tests and `v09_prism_shell.rs`)
- `docs/` — specs (`SPEC_v0.1.md`..`SPEC_v0.9.md`), `OPENCODE_MCP.md`, skills, GBNF grammars
  (`prism.gbnf`, `prism_think.gbnf`, `prism_shell.gbnf`, `prism_shell_untrusted.gbnf`), reports
- `audit/JUDGE_REPORT_V09.md` — full 8-round audit report and honest limitations
  (`audit/JUDGE_REPORT_V08.md` is kept as the historical v0.8 original)
- `eval_kit/` — benchmark, repair evaluation and red-team arena
- `benchmarks/prismbench_v1/` — PrismBench v1.0 unseen task set, results and full report
- `stdlib/`, `examples/`, `fixtures/` — library modules, smoke examples and fixtures
- `scripts/verify.ps1` — closed-loop verification harness (23 checks)

## Verification

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
powershell -ExecutionPolicy Bypass -File scripts\verify.ps1
```

Expected: fmt/clippy clean, all tests pass, **23 checks / 0 failed**.

## Security

See [`SECURITY.md`](SECURITY.md) for the threat model, Poka-Yoke guarantees, and the
documented residual limitation on Windows (D1: Rust `read-file`/`file-exists` hardlink behavior; Unix D1 is closed via `std::os::unix::fs::MetadataExt::nlink()`). RT13 and RT26 are closed by
default via `require_os_sandbox: true` + `bwrap`/`sandbox_wrapper` + `env_clear()` and
canonicalized `lib_dir`. Never run `prism-mcp` as root/admin; keep `prism-tools.json`
outside the sandbox and read-only for the workload user.

## Contributing & Security Research (Solo Dev / Resource Limits)

This project is developed solo on an RTX 3060 Ti (8 GB) with a limited GPU budget.
Security researchers and practitioners are invited to run `eval_kit` against frontier
models and share the results, and PRs are welcome for OS-specific sandbox wrappers and
hardening (for example `bubblewrap` profiles on Linux or Windows Job Object / AppContainer
wrappers). RT13 and RT26 are closed by default through `require_os_sandbox: true` +
`env_clear()`; stronger isolation implementations are still welcome. Please include the exact
model, quantization, grammar and sampling settings so results stay reproducible.

## License

Apache-2.0.
