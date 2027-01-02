# Spectrum UV cascade training on the 5325 corpus (cloud runbook)

Template only: never commit real tokens, IPs, server IDs or credentials. Keep secrets in
`/home/ubuntu/prism_cloud.env` (chmod 600) or a local untracked `.env`; start from `.env.example`.

## 1. Wake / unshelve checklist (mandatory)

After the cloud instance wakes from shelve/unshelve:

1. SSH to the GPU instance.
2. **Rotate the old HF token** in `/home/ubuntu/prism_cloud.env` immediately:
   ```bash
   bash training/cloud/run_train_5325.sh --rotate-env
   chmod 600 /home/ubuntu/prism_cloud.env
   ```
   The helper prompts for a fresh `HF_TOKEN` without echoing it, rewrites the env file and
   keeps it private. Never print or commit the token.
3. Confirm the instance is fresh/owned by you, then run the guarded launcher:
   ```bash
   PRISM_ENV_ROTATED=1 bash training/cloud/run_train_5325.sh --stage both
   ```
   The launcher refuses to start unless `PRISM_ENV_ROTATED=1` is set, corpus SHA matches
   `ce9e5714390de53f8d25788e1f745a46445aa6524cec34956c00019cca509064`, row count is 5325,
   and GPU VRAM meets the stage requirement.

## 2. Prerequisites on the instance

- Checkout `Prism-IR` `main` (compiler v1.0.0, release tag `v1.0.0`), build `target/release/prism`.
- Python 3.10+ with `torch`, `transformers`, `peft`, `trl`, `datasets`, `huggingface_hub`,
  `safetensors`, `accelerate`, and `llama.cpp` (`convert_hf_to_gguf.py`,
  `convert_lora_to_gguf.py`, `llama-quantize`, `llama-imatrix`). Verify imports before launch:
  `python3 -c "import torch, transformers, peft, trl, datasets, accelerate, huggingface_hub"`.
- Student base model `Nanbeige/Nanbeige4.3-3B` (public Apache-2.0, BF16, custom code with
  `trust_remote_code=True`, Looped Transformer 22 layers x 2 loops, vocab 166144; the script
  pads the 166107-entry tokenizer vocab in the llama.cpp Nanbeige converter). It needs native
  bfloat16 (RTX 3090/4090 24 GB fit `--stage student` at the 20 GiB gate).
- 5325-record corpus at `corpus/spectrum_uv_sft_5500.jsonl` from private dataset repository
  `CamoDyr/prism-uv-swgb-corpus-private` (or pass `--corpus`).

## 3. Recommended hardware and estimates

| Stage | Model | Recommended GPU | Min VRAM | Disk | Full cycle estimate |
|---|---|---|---:|---:|---|
| student | Nanbeige/Nanbeige4.3-3B (4B class) | 1x A100 40/80GB or H100 80GB | 20 GiB | >= 150 GiB | ~3-6 h (SFT + GRPO + 4 quants + imatrix) |
| teacher | Qwen/Qwen2.5-Coder-32B-Instruct (33B class) | 1x A100 80GB or H100 80GB | 78 GiB | >= 250 GiB | ~6-10 h (SFT + GRPO + cache-safe export + 3 quants + imatrix) |
| both | student then teacher sequentially | 1x A100/H100 80GB | 78 GiB | >= 300 GiB | ~10-16 h |

VRAM notes: teacher BF16 LoRA needs ~64 GiB weights plus activations/optimizer; 40/48 GiB
cards are not sufficient. Student fits 24 GiB class cards for SFT, but cloud A100/H100 is
recommended for GRPO rollouts and quantization. Keep the GPU cache release between stages.

## 4. Staged commands

```bash
# Student only (4B, Hybrid-Thinking, native GRPO sampling 0.6/0.95/20, 4 quants)
PRISM_ENV_ROTATED=1 bash training/cloud/run_train_5325.sh --stage student

# Teacher only (33B, Qwen native sampling 0.7/0.9/20, 3 quants)
PRISM_ENV_ROTATED=1 bash training/cloud/run_train_5325.sh --stage teacher

# Both sequentially in one run
PRISM_ENV_ROTATED=1 bash training/cloud/run_train_5325.sh --stage both
```

Useful overrides (see `python3 scripts/train_cascade_uv_swbg.py --help`):
- `--init-adapter PATH_OR_HF_REPO` to continue from a v1 adapter/checkpoint
  (`--student-init-adapter` / `--teacher-init-adapter` for `--stage both`).
- `--grpo-source combined|grpo600|corpus5325` (default `combined`: 600 GRPO prompts +
  complex corpus categories).
- `--grpo-temperature`, `--grpo-top-p`, `--grpo-top-k` (student defaults 0.6/0.95/20;
  teacher defaults 0.7/0.9/20).
- `--imatrix-max-examples 500` (both profiles, 5325 corpus).

## 5. Outputs and upload

- Quantized GGUF files + imatrix + adapter + `MANIFEST.json` (SHA-256 for every artifact)
  under `artifacts/uv_a_swgb_3b/` (student) and `artifacts/uv_wou_32b/` (teacher).
- Private HF upload targets: `CamoDyr/spectrum-uv-a-swgb-3b-v1` and
  `CamoDyr/spectrum-uv-swgb-wou-32b-v1`; corpus dataset
  `CamoDyr/prism-uv-swgb-corpus-private`.
- Student quants: `Q8_0`, `Q6_K`, `Q4_K_M`, `IQ4_XS`; teacher quants: `Q6_K`,
  `Q4_K_M`, `IQ4_XS`.
- After a successful run verify `MANIFEST.json` hashes, upload commits, and shelve the
  instance (or let the configured auto-shelve hook do it). Rotate the env token again on
  the next wake.

## 6. Safety rules

- No tokens/passwords in shell history, logs, chat, git, or manifests.
- Corpus is private: do not upload it publicly or pass it to untrusted providers.
- Keep `HF_STUDENT_REPO_ID` / `HF_TEACHER_REPO_ID` private (`private=true` required).
- Do not start training on the local laptop; use the cloud A100/H100 GPU.
