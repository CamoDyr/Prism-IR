"""Corpus resolution, SHA-256 verification, dedup vs PrismBench, and GRPO pools."""
from __future__ import annotations

import hashlib
import json
import os
import re
from pathlib import Path
from typing import Any

from . import thinking
from . import tool_schema

EXPECTED_CORPUS_SHA256 = "ce9e5714390de53f8d25788e1f745a46445aa6524cec34956c00019cca509064"
CORPUS_REPO_ID = "CamoDyr/prism-uv-swgb-corpus-private"
SFT_FILENAME = "spectrum_uv_sft_5500.jsonl"
GRPO_FILENAME = "spectrum_uv_grpo_600.jsonl"
COMPLEX_CATEGORIES = (
    "hybrid_compositional",
    "hybrid_v10_files_taint",
    "student_recovery",
    "boundary_contract",
)


def sha256_file(path: str | Path) -> str:
    digest = hashlib.sha256()
    with Path(path).open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def repo_root() -> Path:
    return Path(__file__).resolve().parent.parent.parent


def _candidate_paths(filename: str, repo_root_path: Path) -> list[Path]:
    root = repo_root_path
    return [
        root / "corpus" / filename,
        Path.cwd() / "corpus" / filename,
        root.parent / "prism_outsource_sandbox" / "corpus" / filename,
        root.parent / "Prism-IR-rnd" / "corpus" / filename,
    ]


def resolve_input_file(
    filename: str,
    explicit: str | Path | None = None,
    repo_root_path: Path | None = None,
    env_var: str | None = None,
    allow_download: bool = True,
    repo_id: str = CORPUS_REPO_ID,
) -> Path:
    root = Path(repo_root_path) if repo_root_path else repo_root()
    if explicit and str(explicit).strip():
        p = Path(explicit).expanduser()
        if p.is_file():
            return p.resolve()
    if env_var:
        env_val = os.environ.get(env_var, "").strip()
        if env_val and Path(env_val).is_file():
            return Path(env_val).expanduser().resolve()
    for cand in _candidate_paths(filename, root):
        if cand.is_file():
            return cand.resolve()
    if not allow_download:
        raise FileNotFoundError(f"input file not found: {filename} (looked in {root}, sandbox and cwd)")
    token = os.environ.get("HF_TOKEN", "").strip()
    if not token:
        env_file = root / "training" / "cloud" / ".env"
        if env_file.is_file():
            for line in env_file.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.strip().startswith("HF_TOKEN="):
                    token = line.split("=", 1)[1].strip().strip('"').strip("'")
                    break
    if not token:
        raise FileNotFoundError(f"{filename} not found locally and HF_TOKEN is not set for download")
    try:
        from huggingface_hub import hf_hub_download  # type: ignore
        dest = root / "corpus"
        dest.mkdir(parents=True, exist_ok=True)
        path = hf_hub_download(repo_id=repo_id, filename=filename, token=token, local_dir=str(dest))
        return Path(path).resolve()
    except Exception as exc:  # noqa: BLE001
        raise RuntimeError(f"failed to download {filename} from {repo_id}: {type(exc).__name__}: {exc}") from exc


def words(text: str) -> set[str]:
    return set(re.findall(r"[a-z0-9_]+", str(text).lower()))


def jaccard(a: set[str], b: set[str]) -> float:
    if not a or not b:
        return 0.0
    return len(a & b) / len(a | b)


def load_jsonl(path: str | Path) -> list[dict[str, Any]]:
    path = Path(path)
    if not path.is_file():
        raise FileNotFoundError(f"JSONL not found: {path}")
    rows: list[dict[str, Any]] = []
    with path.open("r", encoding="utf-8") as fh:
        for lineno, line in enumerate(fh, 1):
            if not line.strip():
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError as exc:
                raise RuntimeError(f"{path} line {lineno}: invalid JSON: {exc}") from exc
            if not isinstance(obj, dict):
                raise RuntimeError(f"{path} line {lineno}: expected JSON object")
            rows.append(obj)
    return rows


def load_benchmark_tasks(tasks_path: str | Path | None = None, repo_root_path: Path | None = None) -> list[dict[str, Any]]:
    if tasks_path:
        path = Path(tasks_path)
    else:
        path = (Path(repo_root_path) if repo_root_path else repo_root()) / "benchmarks" / "prismbench_v1" / "tasks.jsonl"
    return load_jsonl(path)


def validate_corpus(
    corpus_path: str | Path,
    expected_sha256: str = EXPECTED_CORPUS_SHA256,
    tasks_path: str | Path | None = None,
    max_jaccard: float = 0.45,
    limit: int | None = None,
    repo_root_path: Path | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    path = Path(corpus_path).resolve()
    if not path.is_file():
        raise FileNotFoundError(f"SFT corpus not found: {path}")
    actual_sha = sha256_file(path)
    if expected_sha256 and actual_sha != expected_sha256:
        raise RuntimeError(f"corpus SHA-256 mismatch: got {actual_sha}, expected {expected_sha256}")
    rows = load_jsonl(path)
    if not rows:
        raise RuntimeError(f"no SFT records loaded from {path}")
    errors: list[str] = []
    seen: set[str] = set()
    think_raw: dict[str, int] = {}
    think_norm: dict[str, int] = {"on": 0, "off": 0}
    categories: dict[str, int] = {}
    profiles: dict[str, int] = {}
    tool_steps = {"prism_run": 0, "prism_shell_step": 0, "prism_inspect_map": 0, "prism_undo": 0}
    tool_records = 0
    for idx, rec in enumerate(rows, 1):
        rid = str(rec.get("id", ""))
        if not rid:
            errors.append(f"line {idx}: missing id")
            continue
        if rid in seen:
            errors.append(f"line {idx}: duplicate id {rid}")
        seen.add(rid)
        for key in ("task", "response", "profile", "source"):
            if not isinstance(rec.get(key), str) or not rec.get(key, "").strip():
                errors.append(f"{rid}: missing non-empty string field {key}")
        if rec.get("profile") not in ("v10", "sw-gb"):
            errors.append(f"{rid}: unsupported profile {rec.get('profile')!r}")
        if rec.get("source") not in ("compiler-verified-distilled", "compiler-verified-synthetic"):
            errors.append(f"{rid}: unsupported source {rec.get('source')!r}")
        try:
            parsed = thinking.parse_record_think(rec)
            think_norm[parsed["mode"]] += 1
            code = thinking.extract_prism_code(parsed["answer"])
            if not code.strip():
                errors.append(f"{rid}: empty code after think extraction")
        except Exception as exc:  # noqa: BLE001
            errors.append(f"{rid}: {exc}")
            parsed = None
        raw_mode = rec.get("think_mode")
        key = "missing" if raw_mode is None else str(raw_mode)
        think_raw[key] = think_raw.get(key, 0) + 1
        cat = str(rec.get("category", "unknown"))
        categories[cat] = categories.get(cat, 0) + 1
        profiles[str(rec.get("profile", "?"))] = profiles.get(str(rec.get("profile", "?")), 0) + 1
        if rec.get("steps"):
            tool_records += 1
            try:
                steps = tool_schema.canonicalize_steps(rec)
                for step in steps:
                    tool_steps[step["name"]] = tool_steps.get(step["name"], 0) + 1
            except Exception as exc:  # noqa: BLE001
                errors.append(str(exc))
        if len(errors) >= 20:
            break
    if errors:
        raise RuntimeError("corpus validation failed: " + "; ".join(errors[:20]))
    tasks = load_benchmark_tasks(tasks_path, repo_root_path=repo_root_path)
    task_sets = [words(t.get("task", "")) for t in tasks]
    kept: list[dict[str, Any]] = []
    dropped: list[dict[str, Any]] = []
    max_seen = 0.0
    for rec in rows:
        rw = words(rec.get("task", ""))
        best = max((jaccard(rw, tw) for tw in task_sets), default=0.0)
        max_seen = max(max_seen, best)
        if best > max_jaccard:
            dropped.append({"id": rec.get("id"), "jaccard": round(best, 4)})
        else:
            kept.append(rec)
    if limit is not None:
        kept = kept[:limit]
    if not kept:
        raise RuntimeError("no records left after Jaccard dedup")
    stats = {
        "path": str(path),
        "bytes": path.stat().st_size,
        "sha256": actual_sha,
        "sha256_expected": expected_sha256,
        "sha256_ok": (not expected_sha256) or actual_sha == expected_sha256,
        "records_raw": len(rows),
        "records": len(kept),
        "records_dropped_dedup": len(dropped),
        "dropped_sample": dropped[:20],
        "max_jaccard": round(max_seen, 4),
        "jaccard_threshold": max_jaccard,
        "benchmark_tasks": len(tasks),
        "think_mode_raw": think_raw,
        "think_mode_normalized": think_norm,
        "categories": categories,
        "profiles": profiles,
        "tool_records": tool_records,
        "tool_steps": tool_steps,
    }
    return kept, stats


def normalize_grpo_records(rows: list[dict[str, Any]], source: str) -> list[dict[str, str]]:
    out: list[dict[str, str]] = []
    seen_ids: set[str] = set()
    for idx, rec in enumerate(rows, 1):
        task = str(rec.get("task", "")).strip()
        profile = str(rec.get("profile", ""))
        if not task:
            raise RuntimeError(f"GRPO {source} row {idx}: empty task")
        if profile not in ("v10", "sw-gb"):
            raise RuntimeError(f"GRPO {source} row {idx}: unsupported profile {profile!r}")
        rid = str(rec.get("id") or f"{source}-{idx:04d}")
        if rid in seen_ids:
            rid = f"{source}-{idx:04d}-{rid}"
        seen_ids.add(rid)
        out.append({"id": rid, "profile": profile, "task": task})
    return out


def build_grpo_pool(
    corpus_records: list[dict[str, Any]],
    source: str = "combined",
    grpo_file: str | Path | None = None,
    repo_root_path: Path | None = None,
) -> list[dict[str, str]]:
    """Return deduplicated GRPO prompt records for combined/grpo600/corpus5325."""
    if source not in ("combined", "grpo600", "corpus5325"):
        raise ValueError(f"unsupported --grpo-source {source!r}")
    root = Path(repo_root_path) if repo_root_path else repo_root()
    if source in ("combined", "grpo600"):
        path = resolve_input_file(
            GRPO_FILENAME,
            explicit=grpo_file,
            repo_root_path=root,
            env_var="PRISM_GRPO_FILE",
            allow_download=True,
        )
        base = normalize_grpo_records(load_jsonl(path), "grpo600")
        if source == "grpo600":
            return base
    else:
        base = []
    extra = normalize_grpo_records(
        [r for r in corpus_records if str(r.get("category", "")) in COMPLEX_CATEGORIES],
        "complex",
    )
    if source == "corpus5325":
        return normalize_grpo_records(corpus_records, "corpus")
    merged: list[dict[str, str]] = []
    seen: set[str] = set()
    for rec in base + extra:
        key = re.sub(r"\s+", " ", rec["task"]).strip().lower()
        if key in seen:
            continue
        seen.add(key)
        merged.append(rec)
    return merged


def corpus_summary(stats: dict[str, Any]) -> dict[str, Any]:
    # JSON-safe copy for manifests (no rows).
    return dict(stats)
