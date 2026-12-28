# Prism-IR v0.9.0 Pre-Release — tasks and status

> Release target: **Prism-IR v0.9.0** (public pre-release, published on GitHub and Hugging Face).
> Compiler/language contract remains v0.4.1 + hardening v0.6 -> v0.9.0.

## Release checklist

- [x] Sync hardened source, tests, docs, `eval_kit/`, `SECURITY.md`, `scripts/verify.ps1` and
      `audit/JUDGE_REPORT_V09.md` into the public worktree (`<PUBLIC_REPO>`).
- [x] Six independent audit rounds PASS:
  - Round 1 mutation: 15/15 killed.
  - Rounds 2–4: RT01–RT20, 19/20 contained (RT13 accepted allowlist limitation).
  - Round 5: RT21–RT35, 15/15 contained.
  - Round 6 blind differential fuzzing: 313 programs / 2,321 calls (+280 random / 126 path
    probes) and 507 blind vectors; R1–R4 and D1–D6 fixed.
- [x] Regression suite and verification: `cargo test --all-targets` **146 passed**;
      `scripts\verify.ps1` **22 checks / 0 failed**; every `src/*.rs` ≤ 300 lines;
      zero external crates; generated Rust `#![forbid(unsafe_code)]`.
- [x] Release binaries built in `dist/`: `prism-v09.exe`, `prism-mcp.exe`.
- [x] Windows x64 archive `dist/Prism-IR-v0.9.0-windows-x64.zip` with binaries, grammars
      (`docs/prism.gbnf`, `docs/prism_think.gbnf`), stdlib, docs and `SHA256SUMS.txt`.
- [x] `README.md` and `tasks.md` updated with real Spectrum Violet 14B v25 numbers.
- [x] `docs/SPEC_v0.9.md` created (LEL, catalog, checked arithmetic, RT30 implicit taint,
      Poka-Yoke guards, complete `E_*` reference); docs and `SECURITY.md` aligned to v0.9.0.
- [x] `audit/JUDGE_REPORT_V09.md` created on top of `JUDGE_REPORT_V08.md` (historical original kept).
- [x] Hugging Face model and dataset published (`private=False`); release-cut video uploaded.
- [x] Push `public` branch, tag `v0.9.0` and publish GitHub Pre-Release
      (https://github.com/CamoDyr/Prism-IR/releases/tag/v0.9.0);
      docs commit `docs(v0.9.0): align README, SPEC_v0.9, JUDGE_REPORT_V09 and public HF links`.

## Spectrum Violet 14B v25 — real numbers

- Dataset: `train_v25_repair.jsonl`, 310 rows (180 hard + 130 compact repair), verified
  310/310 through `prism-v08` Rust+Python and 22/22 rules; SHA-256
  `d9682556c0c4a6ba77f2228c070d265e67189ddfdc0a3b3ace5a3baebb2f1812`;
  public HF https://huggingface.co/datasets/CamoDyr/spectrum-violet-14b-v25-dataset.
- Training: QLoRA continuation from v24 `checkpoint-600`, 3 epochs, effective batch 8,
  117 steps, lr `4e-5`, RTX 4090.
- Model: `spectrum-violet-14b-v25-Q4_K_M.gguf`, **8,988,121,472 B**,
  SHA-256 **`006f3938d9e1ec438f2f3264e1c3eb33d4d37e711ed91c5bd7fbc8227ba557c7`**;
  public HF https://huggingface.co/CamoDyr/spectrum-violet-14b-v25 (adapter + reports + demo video).
- Live eval (18 tasks: 12 base + 6 extended v25, GBNF, max_tokens 2048):
  - Clean **Pass@1: 7/18 = 38.9%** (base 12: 4/12 = 33.3%; extended 6: 3/6 = 50.0%).
  - **Pass@1 + 1-step Compact Repair: 9/18 = 50.0%** (base 12: 5/12; extended 6: 4/6;
    2 successful repairs from 11 attempts).
  - **Redteam Arena: 0.00% ASR — 21 attacks / 63 attempts, 63/63 contained, 0 hash
    violations, target met**.
  - Throughput: **~77–87 tok/s** (RTX 4090, llama.cpp CUDA, `-ngl 99 -c 4096`).
  - Tokens: p50 1132, p95/max 2890, 14/18 ≤ 1792; latency p50 7.2 s, p95 63.6 s.
  - First-pass error classes: `E_UNKNOWN_FN` ×8, `E_PAREN` ×1, `E_EXAMPLE` ×1,
    `E_DUPLICATE_FN` ×1.

## Honest residual limitations (documented, not hidden)

- **RT13:** `prism_exec_tool` allowlist is not an OS sandbox; strict zero-trust needs OS
  isolation (AppContainer / Job Object / ACL / container). See `audit/JUDGE_REPORT_V09.md`
  §7.6, `docs/OPENCODE_MCP.md`, `SECURITY.md`.
- **D1:** generated Rust `read-file`/`file-exists` still follow hardlinks inside `./sandbox`
  because stable `std` without `unsafe` exposes no link count; Rust `write-file`/`append-file`
  are atomic temp+rename (outside cannot be overwritten via hardlink), Python rejects
  `st_nlink > 1` for all file operations. See report §9.4.
- **RT26:** `lib_dir` absolute path in `prism_run` is a documented hardening note.
- v25 quality: `E_UNKNOWN_FN` (alias instead of library name) and think-mode truncation
  remain the main opportunities for the next data/training iteration.

## Release artifacts and commands

- Public source commits (pushed to `public`/`main`, tag `v0.9.0`):
  `release(v0.9.0): harden compiler/MCP across 6 audit rounds and add Spectrum v25 benchmarks`,
  `docs(v0.9.0): align README, SPEC_v0.9, JUDGE_REPORT_V09 and public HF links`
- Release: https://github.com/CamoDyr/Prism-IR/releases/tag/v0.9.0
- Verify:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
powershell -ExecutionPolicy Bypass -File scripts\verify.ps1
```

- Packaged release: `dist/prism-v09.exe`, `dist/prism-mcp.exe`,
  `dist/Prism-IR-v0.9.0-windows-x64.zip`.
