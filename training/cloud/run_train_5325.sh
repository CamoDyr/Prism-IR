#!/usr/bin/env bash
# Spectrum UV-A 4B + WoU 33B cascade training on the 5325-record corpus.
# Template only: no secrets/IPs are stored here. Use .env.example as a reference.
set -Eeuo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ENV_FILE="${PRISM_CLOUD_ENV:-/home/ubuntu/prism_cloud.env}"
REPO_DIR="${REPO_DIR:-$HOME/Prism-IR}"
CORPUS="${CORPUS:-$REPO_DIR/corpus/spectrum_uv_sft_5500.jsonl}"
EXPECTED_SHA="${CORPUS_SHA256:-ce9e5714390de53f8d25788e1f745a46445aa6524cec34956c00019cca509064}"
STAGE="${STAGE:-both}"
GRPO_SOURCE="${GRPO_SOURCE:-combined}"
LLAMA_CPP_DIR="${LLAMA_CPP_DIR:-$HOME/llama.cpp}"
PRISM_BIN="${PRISM_BIN:-$REPO_DIR/target/release/prism}"
LOG_DIR="${LOG_DIR:-$REPO_DIR/artifacts/cloud_logs}"

rotate_env() {
  local env_path="$1"
  python3 - "$env_path" <<'PY'
import getpass, os, re, sys
from pathlib import Path
path = Path(sys.argv[1])
new_token = getpass.getpass("New HF_TOKEN (hidden, not logged): ").strip()
if not new_token:
    raise SystemExit("empty token; aborting")
lines = path.read_text(encoding="utf-8").splitlines() if path.exists() else []
found = False
for i, line in enumerate(lines):
    if line.startswith("HF_TOKEN="):
        lines[i] = "HF_TOKEN=" + new_token
        found = True
        break
if not found:
    lines.append("HF_TOKEN=" + new_token)
path.write_text("\n".join(lines) + "\n", encoding="utf-8")
try:
    os.chmod(path, 0o600)
except OSError:
    pass
print(f"updated HF_TOKEN in {path} (value hidden)")
PY
}

if [[ "${1:-}" == "--rotate-env" ]]; then
  rotate_env "$ENV_FILE"
  echo "Now run: PRISM_ENV_ROTATED=1 bash $0 --stage $STAGE"
  exit 0
fi

# Parse simple flags.
while [[ $# -gt 0 ]]; do
  case "$1" in
    --stage) STAGE="${2:-}"; shift 2 ;;
    --env-file) ENV_FILE="${2:-}"; shift 2 ;;
    --corpus) CORPUS="${2:-}"; shift 2 ;;
    --repo-dir) REPO_DIR="${2:-}"; shift 2 ;;
    --help|-h)
      cat <<EOF
Usage: PRISM_ENV_ROTATED=1 bash $0 [--stage student|teacher|both] [--env-file PATH]
Wake flow: bash $0 --rotate-env   (rotates HF_TOKEN in /home/ubuntu/prism_cloud.env)
EOF
      exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

echo "================================================================================"
echo "  WAKE/UNSHELVE REMINDER: rotate /home/ubuntu/prism_cloud.env before training!"
echo "  Command: bash $SCRIPT_DIR/run_train_5325.sh --rotate-env"
echo "  Then:    PRISM_ENV_ROTATED=1 bash $SCRIPT_DIR/run_train_5325.sh --stage $STAGE"
echo "================================================================================"
if [[ "${PRISM_ENV_ROTATED:-0}" != "1" ]]; then
  echo "Refusing to start: set PRISM_ENV_ROTATED=1 only after rotating $ENV_FILE" >&2
  exit 2
fi
if [[ ! -f "$ENV_FILE" ]]; then
  echo "missing env file: $ENV_FILE (copy .env.example and fill placeholders)" >&2
  exit 2
fi
chmod 600 "$ENV_FILE" 2>/dev/null || true
set -a
# shellcheck disable=SC1090
source "$ENV_FILE"
set +a

export HF_TOKEN HF_STUDENT_REPO_ID HF_TEACHER_REPO_ID HF_DATASET_REPO_ID
export PRISM_BIN LLAMA_CPP_DIR

case "$STAGE" in
  student) MIN_VRAM_GB=20 ;;
  teacher) MIN_VRAM_GB=78 ;;
  both)    MIN_VRAM_GB=78 ;;
  *) echo "unsupported --stage: $STAGE (use student|teacher|both)" >&2; exit 2 ;;
esac

mkdir -p "$LOG_DIR"
echo "=== cascade 5325 start $(date -u +%Y-%m-%dT%H:%M:%SZ) stage=$STAGE grpo=$GRPO_SOURCE ==="
echo "timing budget: student 3-6h (SFT+GRPO+export), teacher 6-10h; both 10-16h on A100/H100 80GB"
if ! command -v nvidia-smi >/dev/null 2>&1; then
  echo "nvidia-smi not found; refusing to train without CUDA GPU" >&2
  exit 2
fi
nvidia-smi --query-gpu=name,memory.total,memory.free --format=csv,noheader || true
VRAM_GB="$(nvidia-smi --query-gpu=memory.total --format=csv,noheader,nounits | head -n1 | awk '{printf "%.0f", $1/1024}')"
echo "detected VRAM_GB=$VRAM_GB required>=${MIN_VRAM_GB}"
if [[ "${VRAM_GB:-0}" -lt "$MIN_VRAM_GB" ]]; then
  echo "insufficient VRAM for stage $STAGE: need ${MIN_VRAM_GB} GiB, found ${VRAM_GB} GiB" >&2
  exit 2
fi
df -h "$REPO_DIR" | tail -n 1 || true
if [[ ! -f "$CORPUS" ]]; then
  echo "corpus missing: $CORPUS; download spectrum_uv_sft_5500.jsonl from HF dataset repo first" >&2
  exit 2
fi
GOT_SHA="$(python3 - "$CORPUS" <<'PY'
import hashlib, sys
h = hashlib.sha256()
with open(sys.argv[1], "rb") as f:
    for c in iter(lambda: f.read(1 << 20), b""):
        h.update(c)
print(h.hexdigest())
PY
)"
if [[ "$GOT_SHA" != "$EXPECTED_SHA" ]]; then
  echo "corpus SHA256 mismatch: got=$GOT_SHA expected=$EXPECTED_SHA" >&2
  exit 2
fi
ROWS="$(wc -l < "$CORPUS")"
if [[ "$ROWS" != "5325" ]]; then
  echo "corpus row count mismatch: got=$ROWS expected=5325" >&2
  exit 2
fi
echo "corpus OK: sha256=$GOT_SHA rows=$ROWS"

cd "$REPO_DIR"
LOG_FILE="$LOG_DIR/train_${STAGE}_$(date -u +%Y%m%dT%H%M%SZ).log"
START_TS="$(date +%s)"
python3 -u scripts/train_cascade_uv_swbg.py \
  --stage "$STAGE" \
  --corpus "$CORPUS" \
  --grpo-source "$GRPO_SOURCE" \
  --prism-bin "$PRISM_BIN" \
  --lib-dir "$REPO_DIR/stdlib" \
  --llama-cpp-dir "$LLAMA_CPP_DIR" \
  2>&1 | tee "$LOG_FILE"
END_TS="$(date +%s)"
echo "=== cascade 5325 done stage=$STAGE elapsed=$((END_TS-START_TS))s log=$LOG_FILE ==="
echo "Instance can now be shelved; if auto-shelve is configured, verify server status after exit."
