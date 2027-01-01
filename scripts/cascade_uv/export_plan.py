"""Dry-run export plans, quant sets, imatrix selection and MANIFEST schema."""
from __future__ import annotations

from typing import Any

STUDENT_QUANT_TYPES = ("Q8_0", "Q6_K", "Q4_K_M", "IQ4_XS")
TEACHER_QUANT_TYPES = ("Q6_K", "Q4_K_M", "IQ4_XS")
STUDENT_HF_REPO = "CamoDyr/spectrum-uv-a-swgb-3b-v1"
TEACHER_HF_REPO = "CamoDyr/spectrum-uv-swgb-wou-32b-v1"
DATASET_HF_REPO = "CamoDyr/prism-uv-swgb-corpus-private"
IMATRIX_PROFILES = ("sw-gb", "v10")
# Native defaults: Nanbeige4.3-3B (4B) from the technical report/task; Qwen2.5-Coder-32B compatible.
GRPO_DEFAULTS = {
    "student": {"temperature": 0.6, "top_p": 0.95, "top_k": 20, "max_completion_length": 1024},
    "teacher": {"temperature": 0.7, "top_p": 0.9, "top_k": 20, "max_completion_length": 768},
}


def resolve_grpo_sampling(
    stage: str,
    temperature: float | None = None,
    top_p: float | None = None,
    top_k: int | None = None,
    max_completion_length: int | None = None,
) -> dict[str, Any]:
    if stage not in GRPO_DEFAULTS:
        raise ValueError(f"unsupported GRPO stage {stage!r}")
    base = GRPO_DEFAULTS[stage]
    return {
        "temperature": float(temperature) if temperature is not None else float(base["temperature"]),
        "top_p": float(top_p) if top_p is not None else float(base["top_p"]),
        "top_k": int(top_k) if top_k is not None else int(base["top_k"]),
        "max_completion_length": int(max_completion_length) if max_completion_length is not None else int(base["max_completion_length"]),
    }


def imatrix_candidates(records: list[dict[str, Any]], profiles: tuple[str, ...] = IMATRIX_PROFILES, max_examples: int = 500) -> list[dict[str, Any]]:
    """Deterministic stratified imatrix selection from corpus records."""
    by_profile: dict[str, list[dict[str, Any]]] = {p: [] for p in profiles}
    for rec in records:
        p = str(rec.get("profile", ""))
        if p in by_profile:
            by_profile[p].append(rec)
    selected: list[dict[str, Any]] = []
    if max_examples <= 0 or max_examples >= len(records):
        # Interleave profiles deterministically while preserving category diversity.
        for rec in records:
            if rec.get("profile") in profiles:
                selected.append(rec)
        return selected
    per = max(1, max_examples // len(profiles))
    for profile in profiles:
        rows = by_profile.get(profile, [])
        if not rows:
            continue
        step = max(1, len(rows) // per)
        picked = rows[::step][:per]
        selected.extend(picked)
    return selected[:max_examples]


def export_plan(stage: str, corpus_stats: dict[str, Any] | None = None, imatrix_max_examples: int = 500) -> dict[str, Any]:
    if stage == "student":
        quants = list(STUDENT_QUANT_TYPES)
        repo = STUDENT_HF_REPO
    elif stage == "teacher":
        quants = list(TEACHER_QUANT_TYPES)
        repo = TEACHER_HF_REPO
    else:
        raise ValueError(f"unsupported export stage {stage!r}")
    return {
        "stage": stage,
        "quant_types": quants,
        "imatrix": {
            "profiles": list(IMATRIX_PROFILES),
            "max_examples": int(imatrix_max_examples),
            "corpus_sha256": (corpus_stats or {}).get("sha256", ""),
            "records": (corpus_stats or {}).get("records", 0),
        },
        "manifest_file": "MANIFEST.json",
        "hf_repo_id": repo,
        "dataset_repo_id": DATASET_HF_REPO,
        "uploads_include": ["gguf_quants", "imatrix", "adapter", "MANIFEST.json"],
        "dry_run": True,
    }


def plan_manifest_schema(stage: str) -> dict[str, Any]:
    return {
        "schema": "prism-uv-swbg-manifest/1.0",
        "stage": stage,
        "model_id": "",
        "version": "",
        "corpus": {"path": "", "sha256": "", "records": 0, "think_mode": {}},
        "init_adapter": None,
        "grpo": {"source": "", "temperature": None, "top_p": None, "top_k": None},
        "artifacts": [{"role": "gguf_<quant>", "file": "", "bytes": 0, "sha256": ""}],
        "imatrix": {"file": "", "bytes": 0, "sha256": ""},
        "adapter_files": [],
        "timings": {},
        "upload": {},
    }
