#!/usr/bin/env python3
"""Spectrum UV cascade training for Prism-IR S&W:GB.

Stages:
  student: Nanbeige/Nanbeige4.3-3B in pure BF16 on 1x RTX 4090 24 GB (SFT + GRPO,
           live prism --profile sw-gb reward, imatrix and Q8_0/Q6_K/Q4_K_M/IQ4_XS).
  teacher: Qwen/Qwen2.5-Coder-32B-Instruct or Qwen/Qwen3-32B in BF16 on 1x A100 80 GB,
           saving only a LoRA adapter (never a merged_bf16 duplicate) with disk guards.
  verify:  live prism + rustc verification helper for one corpus record.

The script imports stdlib-only at top level so `--help` and `verify_with_prism_and_rustc`
work on machines without torch/trl installed.
"""
from __future__ import annotations

import argparse
import dataclasses
import hashlib
import inspect
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Iterable, Sequence

try:
    from cascade_uv import corpus as uv_corpus
    from cascade_uv import contract_check as uv_contract
    from cascade_uv import export_plan as uv_export
    from cascade_uv import rewards as uv_rewards
    from cascade_uv import sft_format as uv_sft
    from cascade_uv import thinking as uv_thinking
    from cascade_uv import tool_schema as uv_tools
except ImportError:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from cascade_uv import corpus as uv_corpus
    from cascade_uv import contract_check as uv_contract
    from cascade_uv import export_plan as uv_export
    from cascade_uv import rewards as uv_rewards
    from cascade_uv import sft_format as uv_sft
    from cascade_uv import thinking as uv_thinking
    from cascade_uv import tool_schema as uv_tools

VERSION = "1.0-r12"
THINK_OPEN = "<" + "think>"
THINK_CLOSE = "</" + "think>"
SYSTEM_PROMPT = (
    "You are Spectrum UV, a compiler-verified Prism-IR assistant for the v10 and S&W:GB profiles. "
    "Follow the requested task exactly and target the profile named in the task. Think in a compact "
    f"{THINK_OPEN}...{THINK_CLOSE} block before complex S&W:GB composition or v10 taint work; "
    "answer simple requests immediately with an empty think block. When emitting Prism-IR code, "
    "include explicit (cap ...) clauses, non-trivial contracts and literal examples required by the "
    "profile (sw-gb requires cap none with explicit pre/post and examples), and never include long "
    "hidden reasoning. For tool work use the XML "
    "<tool_call><function=NAME><parameter=KEY>value</parameter></function></tool_call> format: "
    "prism_shell_step takes a step string \"(step (...))\" and prism_run takes code or file and "
    "profile; never emit malformed tool arguments."
)
STUDENT_MODEL = "Nanbeige/Nanbeige4.3-3B"
TEACHER_MODELS = ("Qwen/Qwen2.5-Coder-32B-Instruct", "Qwen/Qwen3-32B")
STUDENT_QUANT_TYPES = ("Q8_0", "Q6_K", "Q4_K_M", "IQ4_XS")
QUANT_TYPES = STUDENT_QUANT_TYPES
TEACHER_QUANT_TYPES = ("Q6_K", "Q4_K_M", "IQ4_XS")
WEIGHT_DECAY = 0.015
TEACHER_WEIGHT_DECAY = 0.01
TARGET_MODULES = {
    "Nanbeige/Nanbeige4.3-3B": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    "Qwen/Qwen2.5-Coder-32B-Instruct": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    "Qwen/Qwen3-32B": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
}
GIB = 1024 ** 3


def log(message: str) -> None:
    print(f"[cascade {time.strftime('%H:%M:%S')}] {message}", flush=True)


def sha256_file(path: str | Path) -> str:
    digest = hashlib.sha256()
    with Path(path).open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def metrics_from_history(history: list[dict[str, Any]]) -> dict[str, Any]:
    numeric: list[dict[str, Any]] = []
    for row in history:
        cleaned: dict[str, Any] = {}
        for key, value in row.items():
            if isinstance(value, (int, float, str, bool)):
                cleaned[key] = value
        if cleaned:
            numeric.append(cleaned)
    return {"events": len(numeric), "last": numeric[-1] if numeric else {}, "history_tail": numeric[-20:]}


def write_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")


def ensure_disk_space(path: str | Path, required_bytes: int, label: str) -> None:
    """Fail before a step if the target filesystem cannot hold the planned bytes."""
    target = Path(path)
    probe = target if target.exists() else target.parent
    while not probe.exists() and probe != probe.parent:
        probe = probe.parent
    usage = shutil.disk_usage(str(probe))
    if usage.free < required_bytes:
        raise RuntimeError(
            f"insufficient disk for {label}: need {required_bytes / GIB:.2f} GiB, "
            f"free {usage.free / GIB:.2f} GiB at {probe} "
            f"(total {usage.total / GIB:.2f} GiB)"
        )
    log(f"disk guard OK [{label}]: need {required_bytes / GIB:.2f} GiB, free {usage.free / GIB:.2f} GiB")


def ensure_corpus_loaded(args: Any) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    """Resolve, SHA-check, validate and dedup the 5325 corpus once per invocation."""
    cached_records = getattr(args, "_corpus_records", None)
    if cached_records is not None:
        return cached_records, getattr(args, "_corpus_stats", {})
    repo = Path(__file__).resolve().parent.parent
    expected = getattr(args, "corpus_sha256", uv_corpus.EXPECTED_CORPUS_SHA256)
    path = uv_corpus.resolve_input_file(
        uv_corpus.SFT_FILENAME,
        explicit=getattr(args, "corpus", None),
        repo_root_path=repo,
        env_var="PRISM_CORPUS",
        allow_download=not bool(getattr(args, "no_corpus_download", False)),
    )
    records, stats = uv_corpus.validate_corpus(
        path,
        expected_sha256=expected or "",
        tasks_path=getattr(args, "tasks", None),
        max_jaccard=float(getattr(args, "dedup_max_jaccard", 0.45)),
        limit=None,
        repo_root_path=repo,
    )
    args._corpus_records = records
    args._corpus_stats = stats
    args._corpus_path = str(path)
    log(
        f"corpus validated: records={stats['records']} sha256={stats['sha256'][:12]} "
        f"think={stats['think_mode_normalized']} max_jaccard={stats['max_jaccard']} "
        f"dedup_dropped={stats['records_dropped_dedup']} tool_records={stats['tool_records']}"
    )
    return records, stats


def validate_sft_corpus(corpus_path: str | Path, limit: int | None = None) -> int:
    """Backward-compatible schema/think validator for custom files (no fixed SHA requirement)."""
    repo = Path(__file__).resolve().parent.parent
    path = uv_corpus.resolve_input_file(uv_corpus.SFT_FILENAME, explicit=corpus_path, repo_root_path=repo, allow_download=False)
    records, _stats = uv_corpus.validate_corpus(path, expected_sha256="", limit=limit, repo_root_path=repo)
    return len(records)


def validate_grpo_file(grpo_path: str | Path) -> int:
    repo = Path(__file__).resolve().parent.parent
    path = uv_corpus.resolve_input_file(
        uv_corpus.GRPO_FILENAME, explicit=grpo_path, repo_root_path=repo,
        env_var="PRISM_GRPO_FILE", allow_download=False,
    )
    rows = uv_corpus.normalize_grpo_records(uv_corpus.load_jsonl(path), "grpo600")
    if not rows:
        raise RuntimeError(f"no GRPO prompts in {path}")
    return len(rows)


def run_checked(cmd: Sequence[str], cwd: str | Path | None = None, timeout: int = 300) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        [str(x) for x in cmd],
        cwd=str(cwd) if cwd else None,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed (exit {proc.returncode}): {' '.join(str(x) for x in cmd)}\n"
            f"stdout:\n{proc.stdout[-4000:]}\nstderr:\n{proc.stderr[-4000:]}"
        )
    return proc


def filter_kwargs(obj: Any, kwargs: dict[str, Any]) -> dict[str, Any]:
    """Keep only kwargs accepted by a dataclass or callable signature."""
    if dataclasses.is_dataclass(obj):
        names = {f.name for f in dataclasses.fields(obj)}
    else:
        sig = inspect.signature(obj)
        if any(p.kind == inspect.Parameter.VAR_KEYWORD for p in sig.parameters.values()):
            return dict(kwargs)
        names = set(sig.parameters)
    return {k: v for k, v in kwargs.items() if k in names}


def verify_with_prism_and_rustc(
    record: dict[str, Any],
    prism_bin: str | Path,
    lib_dir: str | Path,
    work_dir: str | Path | None = None,
) -> dict[str, Any]:
    """Run the real compiler pipeline for one corpus record.

    v10: prism check -> prism build --target rust -> rustc --test.
    sw-gb: prism check -> prism build --target rust-nostd -> rustc --crate-type lib
           (-D warnings, no_std/forbid(unsafe_code) header) -> rustc --test.
    """
    if not isinstance(record, dict):
        raise TypeError("record must be a dict")
    profile = str(record.get("profile", ""))
    try:
        parsed = uv_thinking.parse_record_think(record)
        response = uv_thinking.extract_prism_code(parsed["answer"])
    except Exception:
        response = uv_thinking.extract_prism_code(str(record.get("response", "")))
    if profile not in ("v10", "sw-gb") or not response.strip():
        return {"ok": False, "record_id": record.get("id"), "error": "record needs profile v10/sw-gb and non-empty response"}
    prism = Path(prism_bin).expanduser().resolve()
    stdlib = Path(lib_dir).expanduser().resolve()
    if not prism.is_file():
        return {"ok": False, "record_id": record.get("id"), "error": f"prism binary not found: {prism}"}
    if not stdlib.is_dir():
        return {"ok": False, "record_id": record.get("id"), "error": f"stdlib dir not found: {stdlib}"}
    rustc = shutil.which("rustc")
    if not rustc:
        for candidate in (Path.home() / ".cargo" / "bin" / "rustc", Path("/usr/local/bin/rustc")):
            if candidate.is_file():
                rustc = str(candidate)
                break
    if not rustc:
        return {"ok": False, "record_id": record.get("id"), "error": "rustc not found in PATH"}
    owned = work_dir is None
    base = Path(tempfile.mkdtemp(prefix="spectrum_verify_")) if owned else Path(work_dir)
    base.mkdir(parents=True, exist_ok=True)
    result: dict[str, Any] = {"ok": False, "record_id": record.get("id"), "profile": profile, "stages": {}}
    target = "rust-nostd" if profile == "sw-gb" else "rust"
    source = base / "candidate.prism"
    generated = base / "candidate.rs"
    try:
        source.write_text(response, encoding="utf-8", newline="\n")
        cmd_check = [prism, "check", source, "--profile", profile, "--lib-dir", stdlib, "--diag-mode", "compact"]
        cp = subprocess.run([str(x) for x in cmd_check], cwd=base, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
        result["stages"]["check"] = {"ok": cp.returncode == 0, "output": cp.stdout.strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "prism check failed"
            return result
        cmd_build = [prism, "build", source, "--profile", profile, "--target", target,
                     "--lib-dir", stdlib, "--diag-mode", "compact", "-o", generated]
        cp = subprocess.run([str(x) for x in cmd_build], cwd=base, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
        result["stages"]["build"] = {"ok": cp.returncode == 0, "output": cp.stdout.strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "prism build failed"
            return result
        rust_src = generated.read_text(encoding="utf-8")
        if profile == "sw-gb":
            if not rust_src.startswith("#![no_std]\n#![forbid(unsafe_code)]"):
                result["error"] = "sw-gb generated source missing no_std/forbid(unsafe_code) header"
                return result
            lib_out = base / "candidate.rlib"
            cp = subprocess.run([rustc, "--edition", "2021", "--crate-type", "lib", "-D", "warnings", generated, "-o", lib_out],
                                cwd=base, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
            result["stages"]["rustc_lib"] = {"ok": cp.returncode == 0, "output": (cp.stderr or cp.stdout).strip()[-1500:]}
            if cp.returncode != 0:
                result["error"] = "rustc --crate-type lib failed"
                return result
        exe = base / ("candidate_tests.exe" if os.name == "nt" else "candidate_tests")
        cp = subprocess.run([rustc, "--edition", "2021", "--test", "-D", "warnings", generated, "-o", exe],
                            cwd=base, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
        result["stages"]["rustc_test_build"] = {"ok": cp.returncode == 0, "output": (cp.stderr or cp.stdout).strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "rustc --test failed"
            return result
        cp = subprocess.run([exe, "--test-threads=1"], cwd=base, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
        result["stages"]["tests_run"] = {"ok": cp.returncode == 0, "output": (cp.stdout or cp.stderr).strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "generated tests failed"
            return result
        result["ok"] = True
        return result
    except Exception as exc:
        result["error"] = f"{type(exc).__name__}: {exc}"
        return result
    finally:
        if owned:
            shutil.rmtree(base, ignore_errors=True)


def resolve_lora_targets(model_id: str) -> list[str]:
    normalized = model_id.strip()
    for known, modules in TARGET_MODULES.items():
        if normalized == known or normalized.lower() == known.lower():
            return list(modules)
    low = normalized.lower()
    if "nanbeige" in low or "qwen" in low:
        return ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"]
    log(f"using default LoRA target modules for checkpoint/model {model_id}")
    return ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"]


def resolve_attention_implementation(preference: str = "auto") -> str:
    if preference in ("flash_attention_2", "sdpa", "eager"):
        return preference
    try:
        import torch  # type: ignore
        if hasattr(torch.nn.functional, "scaled_dot_product_attention"):
            try:
                from transformers.utils import is_flash_attn_2_available  # type: ignore
                if is_flash_attn_2_available():
                    return "flash_attention_2"
            except Exception:
                pass
            return "sdpa"
    except Exception:
        pass
    return "sdpa"


def apply_chat_template_checked(tokenizer: Any, messages: list[dict[str, Any]], add_generation_prompt: bool) -> str:
    """Render with explicit enable_thinking=False and enforce no dangling think prefix."""
    try:
        rendered = tokenizer.apply_chat_template(
            messages,
            tokenize=False,
            add_generation_prompt=add_generation_prompt,
            enable_thinking=False,
        )
    except TypeError as exc:
        raise RuntimeError(
            "tokenizer.apply_chat_template does not accept enable_thinking=False; "
            "update the tokenizer/template instead of silently enabling thinking"
        ) from exc
    if not isinstance(rendered, str):
        raise RuntimeError("apply_chat_template(tokenize=False) must return str")
    if rendered.count(THINK_OPEN) > rendered.count(THINK_CLOSE):
        raise RuntimeError("enable_thinking=False left an unclosed think prefix in the rendered prompt")
    return rendered


def tokenize_completion_example(tokenizer: Any, task: str, response: str) -> dict[str, list[int]]:
    """Tokenize one inline task/response with Hybrid-Thinking-aware labels."""
    rec = {
        "id": "inline", "profile": "sw-gb", "task": task, "response": response,
        "source": "compiler-verified-distilled",
    }
    messages, _tools = uv_sft.record_messages(rec, SYSTEM_PROMPT)
    return uv_sft.tokenize_messages_example(tokenizer, messages)


def load_sft_examples(tokenizer: Any, records_or_path: Any, limit: int | None = None) -> list[dict[str, list[int]]]:
    """Load Hybrid-Thinking SFT examples (accepts validated records list or a JSONL path)."""
    if isinstance(records_or_path, (str, Path)):
        records = uv_corpus.load_jsonl(records_or_path)
    else:
        records = list(records_or_path)
    return uv_sft.load_sft_examples(tokenizer, records, SYSTEM_PROMPT, limit=limit)


def make_completion_collator(tokenizer: Any):
    from transformers import DataCollatorForSeq2Seq  # type: ignore
    return DataCollatorForSeq2Seq(tokenizer=tokenizer, padding=True, label_pad_token_id=-100, return_tensors="pt")


def load_tokenizer_and_model(
    model_id: str,
    attn_implementation: str,
    trust_remote_code: bool = True,
    cache_dir: str | None = None,
):
    import torch  # type: ignore
    from transformers import AutoModelForCausalLM, AutoTokenizer  # type: ignore
    tok_kwargs: dict[str, Any] = {"trust_remote_code": trust_remote_code}
    if cache_dir:
        tok_kwargs["cache_dir"] = cache_dir
    tokenizer = AutoTokenizer.from_pretrained(model_id, **tok_kwargs)
    tokenizer.padding_side = "right"
    if tokenizer.pad_token_id is None and tokenizer.eos_token_id is not None:
        tokenizer.pad_token = tokenizer.eos_token
    dtype = torch.bfloat16
    kwargs: dict[str, Any] = {
        "trust_remote_code": trust_remote_code,
        "device_map": {"": 0},
        "attn_implementation": attn_implementation,
    }
    if cache_dir:
        kwargs["cache_dir"] = cache_dir
    try:
        model = AutoModelForCausalLM.from_pretrained(model_id, dtype=dtype, **kwargs)
    except TypeError:
        # Older transformers releases only accept torch_dtype.
        model = AutoModelForCausalLM.from_pretrained(model_id, torch_dtype=dtype, **kwargs)
    return tokenizer, model


def build_lora_model(model, model_id: str):
    from peft import LoraConfig, get_peft_model  # type: ignore
    config = LoraConfig(
        r=16,
        lora_alpha=32,
        lora_dropout=0.05,
        bias="none",
        task_type="CAUSAL_LM",
        target_modules=resolve_lora_targets(model_id),
    )
    model = get_peft_model(model, config)
    model.print_trainable_parameters()
    return model


def sanitize_tied_weights(model: Any) -> None:
    modules = getattr(model, "modules", None)
    if not callable(modules):
        return
    try:
        for module in modules():
            if hasattr(module, "_tied_weights_keys"):
                tied = getattr(module, "_tied_weights_keys")
                if tied is not None and not isinstance(tied, dict):
                    try:
                        setattr(module, "_tied_weights_keys", {})
                    except Exception:
                        pass
    except Exception:
        pass


def save_adapter_only(trainer: Any, model: Any, tokenizer: Any, adapter_dir: Path, stage: str) -> None:
    """Persist PEFT adapter only; never create a merged_bf16 duplicate."""
    adapter_dir.mkdir(parents=True, exist_ok=True)
    adapter_guard = 2 * GIB if stage == "student" else 4 * GIB
    ensure_disk_space(adapter_dir, adapter_guard, f"{stage} adapter save")
    # Save the PEFT wrapper directly; this writes adapter_config.json and adapter weights only.
    model.save_pretrained(str(adapter_dir))
    tokenizer.save_pretrained(str(adapter_dir))
    files = {p.name for p in adapter_dir.iterdir()}
    if "adapter_config.json" not in files:
        raise RuntimeError(f"adapter save did not produce adapter_config.json in {adapter_dir}")
    if stage == "teacher":
        for bad in ("merged_bf16", "merged_16bit", "merged"):
            if (adapter_dir / bad).exists():
                raise RuntimeError(f"teacher stage must not materialize {bad} duplicate")
    log(f"saved {stage} adapter only at {adapter_dir}")


def make_sft_config(args: Any, output_dir: Path, stage: str) -> Any:
    from trl import SFTConfig  # type: ignore
    kwargs: dict[str, Any] = {
        "output_dir": str(output_dir),
        "per_device_train_batch_size": 1,
        "gradient_accumulation_steps": 8 if stage == "teacher" else 16,
        "learning_rate": 1e-4,
        "weight_decay": TEACHER_WEIGHT_DECAY if stage == "teacher" else WEIGHT_DECAY,
        "warmup_ratio": 0.05,
        "lr_scheduler_type": "cosine",
        "logging_steps": 10,
        "save_steps": 200 if stage == "student" else 100,
        "save_total_limit": 2,
        "max_steps": args.sft_steps,
        "bf16": True,
        "gradient_checkpointing": True,
        "gradient_checkpointing_kwargs": {"use_reentrant": False},
        "report_to": "none",
        "optim": "adamw_torch" if stage == "student" else "adafactor",
        "completion_only_loss": True,
        "dataset_text_field": None,
    }
    for key in ("max_length", "max_seq_length"):
        if key in {f.name for f in dataclasses.fields(SFTConfig)}:
            kwargs[key] = min(args.max_length, 1024) if stage == "teacher" else min(args.max_length, 3072)
    return SFTConfig(**filter_kwargs(SFTConfig, kwargs))


def run_sft_stage(args: Any, stage: str) -> tuple[Path, Any, Any]:
    started = time.time()
    records, corpus_stats = ensure_corpus_loaded(args)
    need_grpo = not getattr(args, "skip_grpo", False)
    if need_grpo:
        _resolve_prism_paths(getattr(args, "prism_bin", None), getattr(args, "lib_dir", None))
    import torch  # type: ignore
    from trl import SFTTrainer  # type: ignore
    out = Path(args.output_dir)
    out.mkdir(parents=True, exist_ok=True)
    write_json(out / "corpus_validation.json", corpus_stats)
    model_id = args.model or (STUDENT_MODEL if stage == "student" else TEACHER_MODELS[0])
    if not torch.cuda.is_available():
        raise RuntimeError("CUDA GPU is required for training")
    total_vram = torch.cuda.get_device_properties(0).total_memory
    min_vram = (20 * GIB) if stage == "student" else (78 * GIB)
    if total_vram < min_vram:
        raise RuntimeError(f"{stage} stage needs at least {min_vram / GIB:.1f} GiB VRAM, found {total_vram / GIB:.1f} GiB")
    if not torch.cuda.is_bf16_supported():
        raise RuntimeError("GPU does not support native bfloat16; refusing non-BF16 student/teacher run")
    base_budget = (16 * GIB) if stage == "student" else (80 * GIB)
    ensure_disk_space(out, base_budget, f"{stage} training setup")
    ensure_disk_space(resolve_hf_cache_dir(args.hf_cache_dir), base_budget, f"{stage} HF cache/model load")
    attn = resolve_attention_implementation(args.attn_implementation)
    log(f"attention implementation: {attn}; trust_remote_code=True")
    tokenizer, base_model = load_tokenizer_and_model(
        model_id, attn, trust_remote_code=True, cache_dir=getattr(args, "hf_cache_dir", None)
    )
    if stage == "student":
        probe = apply_chat_template_checked(tokenizer, [{"role": "system", "content": SYSTEM_PROMPT}, {"role": "user", "content": "hi"}], True)
        if "\u4f60\u662f\u5357\u5317\u9601" in probe or "You are Spectrum UV" not in probe:
            raise RuntimeError("Nanbeige default system prompt leaked or explicit system prompt missing")
    init_adapter = getattr(args, "init_adapter", None)
    if init_adapter:
        from peft import PeftModel  # type: ignore
        adapter_ref = str(init_adapter)
        local_adapter = Path(adapter_ref).expanduser()
        if local_adapter.exists() and not (local_adapter / "adapter_config.json").is_file():
            raise RuntimeError(f"--init-adapter local path missing adapter_config.json: {local_adapter}")
        model = PeftModel.from_pretrained(base_model, adapter_ref, is_trainable=True)
        if hasattr(model, "print_trainable_parameters"):
            model.print_trainable_parameters()
        log(f"continuing {stage} from init adapter: {adapter_ref}")
    else:
        model = build_lora_model(base_model, model_id)
    examples = load_sft_examples(tokenizer, records, limit=args.max_examples)
    log(
        f"tokenized {len(examples)} SFT examples (completion-only labels; "
        f"think={corpus_stats.get('think_mode_normalized')}, tool_records={corpus_stats.get('tool_records')})"
    )
    from datasets import Dataset  # type: ignore
    train_dataset = Dataset.from_list(examples)
    collator = make_completion_collator(tokenizer)
    config = make_sft_config(args, out / "sft_checkpoints", stage)
    trainer_kwargs = {
        "model": model,
        "args": config,
        "train_dataset": train_dataset,
        "data_collator": collator,
        "tokenizer": tokenizer,
        "processing_class": tokenizer,
    }
    sig = inspect.signature(SFTTrainer.__init__)
    if "tokenizer" in sig.parameters and "processing_class" in sig.parameters:
        trainer_kwargs.pop("tokenizer", None)
    trainer = SFTTrainer(**{k: v for k, v in trainer_kwargs.items() if k in sig.parameters})
    ensure_disk_space(out, 4 * GIB, f"{stage} SFT checkpoints")
    trainer.train()
    sft_metrics = metrics_from_history(list(getattr(trainer.state, "log_history", [])))
    sft_metrics.update({
        "stage": stage, "model_id": model_id,
        "elapsed_sec": round(time.time() - started, 3),
        "steps": int(getattr(trainer.state, "global_step", args.sft_steps) or 0),
        "examples": len(examples),
        "init_adapter": str(init_adapter) if init_adapter else None,
        "corpus_records": corpus_stats.get("records"),
    })
    write_json(out / "sft_metrics.json", sft_metrics)
    log(f"SFT metrics: {json.dumps(sft_metrics['last'], ensure_ascii=False)}")
    adapter_dir = out / "adapter"
    save_adapter_only(trainer, model, tokenizer, adapter_dir, stage)
    return adapter_dir, model, tokenizer


def _resolve_prism_paths(prism_bin: str | Path | None = None, lib_dir: str | Path | None = None) -> tuple[Path, Path]:
    default_prism = Path(__file__).resolve().parent.parent / "target" / "release" / ("prism.exe" if os.name == "nt" else "prism")
    raw_prism = prism_bin or os.environ.get("PRISM_BIN") or shutil.which("prism") or default_prism
    raw_lib = lib_dir or os.environ.get("PRISM_STDLIB") or (Path(__file__).resolve().parent.parent / "stdlib")
    prism = Path(raw_prism).expanduser().resolve()
    lib = Path(raw_lib).expanduser().resolve()
    if not prism.is_file():
        raise FileNotFoundError(f"prism binary not found: {prism}")
    if not lib.is_dir():
        raise FileNotFoundError(f"stdlib dir not found: {lib}")
    return prism, lib


def _check_completion_profile(prism: Path, lib_dir: Path, text: str, profile: str) -> bool:
    if not text.strip():
        return False
    with tempfile.TemporaryDirectory(prefix="prism_grpo_") as td:
        src = Path(td) / "candidate.prism"
        src.write_text(text, encoding="utf-8", newline="\n")
        cp = subprocess.run(
            [str(prism), "check", src, "--profile", profile, "--lib-dir", str(lib_dir), "--diag-mode", "compact"],
            cwd=td, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30,
        )
        return cp.returncode == 0


def resolve_grpo_sampling(args: Any, stage: str) -> dict[str, Any]:
    return uv_export.resolve_grpo_sampling(
        stage,
        temperature=getattr(args, "grpo_temperature", None),
        top_p=getattr(args, "grpo_top_p", None),
        top_k=getattr(args, "grpo_top_k", None),
        max_completion_length=getattr(args, "grpo_max_completion_length", None),
    )


def prism_check_reward(completions: Iterable[Any], **kwargs: Any) -> list[float]:
    """Backward-compatible reward wrapper: Hybrid-Thinking split + tool/loop penalties + full compiler pipeline."""
    return uv_rewards.prism_check_reward(completions, **kwargs)


def make_grpo_config(args: Any, out: Path, stage: str = "student") -> Any:
    from trl import GRPOConfig  # type: ignore
    sampling = resolve_grpo_sampling(args, stage)
    kwargs: dict[str, Any] = {
        "output_dir": str(out),
        "learning_rate": 5e-6,
        "per_device_train_batch_size": 1,
        "gradient_accumulation_steps": 2 if stage == "teacher" else 4,
        "num_generations": 2 if stage == "teacher" else 4,
        "max_steps": args.grpo_steps,
        "logging_steps": 1,
        "save_steps": 200,
        "save_total_limit": 2,
        "bf16": True,
        "gradient_checkpointing": True,
        "report_to": "none",
        "use_vllm": False,
        "beta": 0.04,
        "max_completion_length": sampling["max_completion_length"],
        "temperature": sampling["temperature"],
        "top_p": sampling["top_p"],
        "top_k": sampling["top_k"],
    }
    fields = {f.name for f in dataclasses.fields(GRPOConfig)}
    if "max_prompt_length" in fields:
        kwargs["max_prompt_length"] = 1024
    filtered = filter_kwargs(GRPOConfig, kwargs)
    unsupported = {k: kwargs[k] for k in ("top_p", "top_k") if k not in fields}
    if unsupported:
        if "generation_kwargs" in fields:
            gen = dict(filtered.get("generation_kwargs") or {})
            gen.update(unsupported)
            filtered["generation_kwargs"] = gen
        else:
            raise RuntimeError(f"GRPOConfig does not accept sampling parameters: {sorted(unsupported)}")
    if "temperature" not in fields and "generation_kwargs" in fields:
        gen = dict(filtered.get("generation_kwargs") or {})
        gen.setdefault("temperature", sampling["temperature"])
        filtered["generation_kwargs"] = gen
    return GRPOConfig(**filtered)


def run_grpo_stage(args: Any, stage: str, adapter_dir: Path, model: Any, tokenizer: Any) -> dict[str, Any]:
    started = time.time()
    records, _corpus_stats = ensure_corpus_loaded(args)
    _resolve_prism_paths(getattr(args, "prism_bin", None), getattr(args, "lib_dir", None))
    from datasets import Dataset  # type: ignore
    from trl import GRPOTrainer  # type: ignore
    ensure_disk_space(args.output_dir, 8 * GIB if stage == "teacher" else 6 * GIB, f"{stage} GRPO")
    repo = Path(__file__).resolve().parent.parent
    source = getattr(args, "grpo_source", "combined")
    pool = uv_corpus.build_grpo_pool(
        records,
        source=source,
        grpo_file=getattr(args, "grpo_file", None),
        repo_root_path=repo,
    )
    if not pool:
        raise RuntimeError(f"no GRPO prompts for source={source}")
    prompts = [
        {
            "prompt": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": rec["task"]},
            ],
            "profile": rec["profile"],
        }
        for rec in pool
    ]
    log(f"GRPO prompts: {len(prompts)} source={source} profiles={sorted(set(r['profile'] for r in pool))}")
    dataset = Dataset.from_list(prompts)
    out_dir = Path(args.output_dir) / "grpo_checkpoints"
    config = make_grpo_config(args, out_dir, stage)
    sampling = resolve_grpo_sampling(args, stage)
    reward_core = uv_rewards.make_reward_function(
        getattr(args, "prism_bin", None) or (Path(__file__).resolve().parent.parent / "target" / "release" / ("prism.exe" if os.name == "nt" else "prism")),
        getattr(args, "lib_dir", None) or (Path(__file__).resolve().parent.parent / "stdlib"),
        rustc=uv_rewards.find_rustc(),
        run_tests=True,
    )

    def reward_fn(completions: Iterable[Any], prompts: Any = None, profile: Any = None, **reward_kwargs: Any) -> list[float]:
        if prompts is None:
            prompts = reward_kwargs.pop("prompt", None)
        return reward_core(completions, prompts=prompts, profile=profile, **reward_kwargs)

    kwargs = {
        "model": model,
        "args": config,
        "train_dataset": dataset,
        "reward_funcs": [reward_fn],
        "tokenizer": tokenizer,
        "processing_class": tokenizer,
    }
    sig = inspect.signature(GRPOTrainer.__init__)
    if "tokenizer" in sig.parameters and "processing_class" in sig.parameters:
        kwargs.pop("tokenizer", None)
    trainer = GRPOTrainer(**{k: v for k, v in kwargs.items() if k in sig.parameters or k in ("reward_funcs", "train_dataset", "args", "model")})
    trainer.train()
    metrics = metrics_from_history(list(getattr(trainer.state, "log_history", [])))
    metrics.update({
        "stage": stage,
        "prompts": len(prompts),
        "grpo_source": source,
        "sampling": sampling,
        "elapsed_sec": round(time.time() - started, 3),
        "steps": int(getattr(trainer.state, "global_step", args.grpo_steps) or 0),
    })
    write_json(Path(args.output_dir) / "grpo_metrics.json", metrics)
    log(f"GRPO metrics: {json.dumps(metrics['last'], ensure_ascii=False)}")
    return metrics


def run_grpo_student(args: Any, adapter_dir: Path, model: Any, tokenizer: Any) -> None:
    run_grpo_stage(args, "student", adapter_dir, model, tokenizer)


def find_llama_tool(name: str, llama_cpp_dir: str | None) -> str | None:
    variants = [name]
    if os.name == "nt" and not name.lower().endswith((".py", ".exe", ".bat", ".cmd")):
        variants.insert(0, name + ".exe")
    if llama_cpp_dir:
        root = Path(llama_cpp_dir)
        for base in (root, root / "build" / "bin", root / "build" / "bin" / "Release"):
            for variant in variants:
                candidate = base / variant
                if candidate.is_file():
                    return str(candidate)
    for variant in variants:
        found = shutil.which(variant)
        if found:
            return found
    return None


def patch_nanbeige_converter(convert_path: str | Path) -> Path | None:
    """Pad Nanbeige tokenizer vocabulary to config `vocab_size` in llama.cpp converter.

    Nanbeige4.3-3B ships tokenizer.json with 166107 tokens while config.nanbeige
    embedding rows are 166144; upstream ask keeps `tokenizer.ggml.tokens` at
    166107 and llama.cpp then rejects `token_embd.weight` shape. Add UNUSED
    pad tokens so GGUF metadata and embedding rows match.
    """
    convert = Path(convert_path)
    module = convert / "conversion" / "nanbeige.py"
    if not module.is_file():
        module = convert.parent / "conversion" / "nanbeige.py"
    if not module.is_file():
        return None
    text = module.read_text(encoding="utf-8")
    marker = "# prism-ir nanbeige vocab pad"
    if marker in text:
        return module
    replacement = (
        "    def set_vocab(self):\n"
        f"        {marker}\n"
        "        vocab = gguf.LlamaHfVocab(self.dir_model)\n"
        "        tokens = []\n"
        "        scores = []\n"
        "        toktypes = []\n"
        "        for text, score, toktype in vocab.all_tokens():\n"
        "            tokens.append(text)\n"
        "            scores.append(score)\n"
        "            toktypes.append(toktype)\n"
        "        target = int(self.hparams.get('vocab_size', vocab.vocab_size) or vocab.vocab_size)\n"
        "        for i in range(len(tokens), target):\n"
        "            tokens.append(f'[PAD{i}]'.encode('utf-8'))\n"
        "            scores.append(-10000.0)\n"
        "            toktypes.append(gguf.TokenType.UNUSED)\n"
        "        self.gguf_writer.add_tokenizer_model('llama')\n"
        "        self.gguf_writer.add_tokenizer_pre('default')\n"
        "        self.gguf_writer.add_token_list(tokens)\n"
        "        self.gguf_writer.add_token_scores(scores)\n"
        "        self.gguf_writer.add_token_types(toktypes)\n"
        "        special_vocab = gguf.SpecialVocab(self.dir_model, n_vocab=len(tokens))\n"
        "        special_vocab.add_to_gguf(self.gguf_writer)\n\n"
    )
    if "    def set_vocab(self):" in text:
        start = text.index("    def set_vocab(self):")
        end = text.index("    def set_gguf_parameters(self):", start)
        text = text[:start] + replacement + text[end:]
    else:
        anchor = "    def set_gguf_parameters(self):"
        if anchor not in text:
            log(f"nanbeige converter patch skipped: no set_gguf_parameters in {module}")
            return None
        text = text.replace(anchor, replacement + anchor, 1)
    module.write_text(text, encoding="utf-8")
    log(f"patched llama.cpp Nanbeige converter for vocab padding: {module}")
    return module


def resolve_hf_cache_dir(cache_dir: str | None) -> Path:
    if cache_dir:
        return Path(cache_dir)
    if os.environ.get("HF_HUB_CACHE"):
        return Path(os.environ["HF_HUB_CACHE"])
    if os.environ.get("HF_HOME"):
        return Path(os.environ["HF_HOME"]) / "hub"
    return Path.home() / ".cache" / "huggingface" / "hub"


def remove_hf_cache_for_model(model_id: str, cache_dir: str | None) -> None:
    root = resolve_hf_cache_dir(cache_dir)
    slug = "models--" + model_id.replace("/", "--")
    target = root / slug
    if target.exists():
        log(f"removing HF cache snapshot for {model_id}: {target}")
        shutil.rmtree(target, ignore_errors=True)


def _parse_imatrix_profiles(args: Any) -> tuple[str, ...]:
    raw = getattr(args, "imatrix_profiles", "sw-gb,v10") or "sw-gb,v10"
    vals = tuple(x.strip() for x in str(raw).split(",") if x.strip())
    for v in vals:
        if v not in ("sw-gb", "v10"):
            raise ValueError(f"unsupported imatrix profile: {v!r}")
    return vals or ("sw-gb", "v10")


def _resolve_imatrix_input(args: Any) -> Path | None:
    arg = getattr(args, "imatrix_corpus", None)
    if not arg:
        return None
    path = Path(arg)
    if not path.is_file() and path.name == uv_corpus.SFT_FILENAME:
        path = uv_corpus.resolve_input_file(
            uv_corpus.SFT_FILENAME, explicit=arg,
            repo_root_path=Path(__file__).resolve().parent.parent,
            allow_download=False,
        )
    if not path.is_file():
        raise RuntimeError(f"imatrix corpus not found: {path}")
    return path


def prepare_imatrix_text(
    corpus_path: Path,
    out_path: Path,
    max_examples: int | None = 500,
    profiles: tuple[str, ...] = ("sw-gb", "v10"),
) -> Path:
    if corpus_path.suffix.lower() != ".jsonl":
        return corpus_path
    records = uv_corpus.load_jsonl(corpus_path)
    selected = uv_export.imatrix_candidates(records, profiles=tuple(profiles), max_examples=int(max_examples or 0))
    lines: list[str] = []
    for rec in selected:
        task = str(rec.get("task", "")).strip()
        response = str(rec.get("response", "")).strip()
        if task or response:
            lines.append(task)
            lines.append(response)
    if not lines:
        raise RuntimeError(f"imatrix corpus {corpus_path} has no selected text records")
    out_path.write_text("\n\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    log(f"imatrix text prepared: {len(selected)} records profiles={list(profiles)} -> {out_path}")
    return out_path


def export_student_quants(args: Any, adapter_dir: Path, model: Any, tokenizer: Any, model_id: str) -> dict[str, Any]:
    out = Path(args.output_dir) / "quantized"
    out.mkdir(parents=True, exist_ok=True)
    ensure_disk_space(out, 28 * GIB, "student merge/convert/quantize")
    merged_dir = Path(args.output_dir) / "student_export_tmp"
    f16 = out / "student-f16.gguf"
    manifest: dict[str, Any] = {"model_id": model_id, "quants": {}, "imatrix": None}
    completed = False
    try:
        if not args.run_quantize:
            manifest["planned_quants"] = list(QUANT_TYPES)
            manifest["status"] = "dry-run (pass --run-quantize with llama.cpp tools to execute)"
            return manifest
        convert = find_llama_tool("convert_hf_to_gguf.py", args.llama_cpp_dir)
        quantize = find_llama_tool("llama-quantize", args.llama_cpp_dir)
        imatrix_tool = find_llama_tool("llama-imatrix", args.llama_cpp_dir)
        if not convert or not quantize:
            raise RuntimeError("llama.cpp tools convert_hf_to_gguf.py and llama-quantize are required for --run-quantize")
        if not imatrix_tool:
            raise RuntimeError("llama-imatrix is required for imatrix-guided quantization")
        imatrix_corpus = _resolve_imatrix_input(args)
        merged = model.merge_and_unload()
        sanitize_tied_weights(merged)
        shutil.rmtree(merged_dir, ignore_errors=True)
        ensure_disk_space(merged_dir, 12 * GIB, "student merged export")
        merged.save_pretrained(str(merged_dir), safe_serialization=True)
        tokenizer.save_pretrained(str(merged_dir))
        try:
            import gc
            import torch  # type: ignore
            if hasattr(model, "to"):
                model.to("cpu")
            if hasattr(merged, "to"):
                merged.to("cpu")
            gc.collect()
            if torch.cuda.is_available():
                torch.cuda.empty_cache()
        except Exception as exc:
            log(f"cuda cache release skipped: {type(exc).__name__}: {exc}")
        ensure_disk_space(out, 16 * GIB, "student F16 GGUF")
        if "nanbeige" in model_id.lower():
            patch_nanbeige_converter(convert)
        run_checked([sys.executable, convert, str(merged_dir), "--outfile", str(f16), "--outtype", "f16"])
        ensure_disk_space(out, 20 * GIB, "student imatrix and quants")
        imatrix = out / "student-imatrix.dat"
        if imatrix_corpus is not None:
            imatrix_text = prepare_imatrix_text(
                imatrix_corpus, out / "student-imatrix.txt",
                getattr(args, "imatrix_max_examples", 500), _parse_imatrix_profiles(args),
            )
        else:
            imatrix_text = out / "student-imatrix.txt"
            imatrix_text.write_text("Prism-IR S&W:GB\n", encoding="utf-8")
        run_checked([imatrix_tool, "-ngl", "99", "-m", str(f16), "-f", str(imatrix_text), "-o", str(imatrix)], timeout=3600)
        manifest["imatrix"] = {"path": str(imatrix), "bytes": imatrix.stat().st_size if imatrix.exists() else 0, "sha256": sha256_file(imatrix) if imatrix.exists() else ""}
        remaining_guard = len(QUANT_TYPES) * 8 * GIB
        for quant in QUANT_TYPES:
            ensure_disk_space(out, remaining_guard, f"student quant {quant} cumulative")
            qpath = out / f"student-{quant}.gguf"
            cmd = [quantize]
            if imatrix.exists():
                cmd += ["--imatrix", str(imatrix)]
            cmd += [str(f16), str(qpath), quant]
            run_checked(cmd, timeout=3600)
            manifest["quants"][quant] = {"path": str(qpath), "file": qpath.name, "bytes": qpath.stat().st_size, "sha256": sha256_file(qpath) if qpath.exists() else ""}
            remaining_guard = max(0, remaining_guard - 8 * GIB)
        completed = True
        return manifest
    finally:
        shutil.rmtree(merged_dir, ignore_errors=True)
        if completed and f16.exists():
            f16.unlink(missing_ok=True)


def _extract_prism_text(text: str) -> str:
    raw = text.strip()
    m = re.search(r"```(?:prism-ir|prism|lisp|scheme)?\s*(.*?)```", raw, flags=re.DOTALL | re.IGNORECASE)
    if m:
        raw = m.group(1).strip()
    lines = raw.splitlines()
    start = 0
    for i, line in enumerate(lines):
        if line.lstrip().startswith((";", "(fn ")):
            start = i
            break
    return "\n".join(lines[start:]).strip() + "\n"


def generate_distilled_corpus(args: Any, model: Any, tokenizer: Any, out_dir: Path) -> dict[str, Any]:
    """Generate teacher samples, merge with verified corpus, and live-check every record."""
    import torch  # type: ignore
    from concurrent.futures import ThreadPoolExecutor

    prism, lib_dir = _resolve_prism_paths(getattr(args, "prism_bin", None), getattr(args, "lib_dir", None))
    out_dir.mkdir(parents=True, exist_ok=True)
    out_path = out_dir / "distilled_sft.jsonl"
    corpus_source = Path(getattr(args, "_corpus_path", args.corpus))
    if not corpus_source.is_file():
        corpus_source = uv_corpus.resolve_input_file(
            uv_corpus.SFT_FILENAME, explicit=args.corpus,
            repo_root_path=Path(__file__).resolve().parent.parent, allow_download=False,
        )
    source_records = [json.loads(line) for line in corpus_source.read_text(encoding="utf-8").splitlines() if line.strip()]
    sample_count = int(getattr(args, "distill_samples", 8) or 0)
    prompts = source_records[:sample_count]
    generated_valid: list[dict[str, Any]] = []
    generated_attempts = 0
    if sample_count > 0 and prompts:
        log(f"teacher distillation generation: {len(prompts)} prompts")
        model.eval()
        try:
            device = next(model.parameters()).device
        except StopIteration:
            device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
        for idx, rec in enumerate(prompts, 1):
            generated_attempts += 1
            messages = [{"role": "system", "content": SYSTEM_PROMPT}, {"role": "user", "content": str(rec["task"])}]
            try:
                prompt_text = uv_sft.render_generation_prompt(tokenizer, messages)
                encoded = tokenizer(prompt_text, return_tensors="pt", add_special_tokens=False)
                input_ids = encoded["input_ids"].to(device)
                attention = encoded["attention_mask"].to(device)
                with torch.no_grad():
                    outputs = model.generate(
                        input_ids=input_ids,
                        attention_mask=attention,
                        max_new_tokens=384,
                        do_sample=True,
                        temperature=0.6,
                        top_p=0.9,
                        pad_token_id=tokenizer.eos_token_id,
                    )
                continuation = tokenizer.decode(outputs[0][input_ids.shape[1]:], skip_special_tokens=True)
            except Exception as exc:
                log(f"distill prompt {idx} generation failed: {type(exc).__name__}: {exc}")
                continue
            candidate = {
                "id": f"distill-wou-{idx:04d}",
                "profile": rec.get("profile", "sw-gb"),
                "category": "distilled",
                "domain": "teacher_distillation",
                "source": "compiler-verified-distilled",
                "task": str(rec["task"]),
                "response": uv_thinking.extract_prism_code(continuation),
            }
            check = verify_with_prism_and_rustc(candidate, prism, lib_dir, work_dir=out_dir / f"verify_tmp_{idx}")
            if check.get("ok"):
                generated_valid.append(candidate)
                log(f"distill prompt {idx}: accepted")
            else:
                log(f"distill prompt {idx}: rejected ({check.get('error')})")
        shutil.rmtree(out_dir / "verify_tmp", ignore_errors=True)
        for child in out_dir.glob("verify_tmp_*"):
            shutil.rmtree(child, ignore_errors=True)
    records = [dict(rec) for rec in source_records] + generated_valid
    # Ensure every output record passes live prism check.
    def check_record(rec: dict[str, Any]) -> bool:
        try:
            code = uv_thinking.record_answer_code(rec)
        except Exception:
            code = uv_thinking.extract_prism_code(str(rec.get("response", "")))
        with tempfile.TemporaryDirectory(prefix="prism_distill_") as td:
            src = Path(td) / "candidate.prism"
            src.write_text(code, encoding="utf-8", newline="\n")
            cp = subprocess.run(
                [str(prism), "check", str(src), "--profile", str(rec.get("profile", "sw-gb")),
                 "--lib-dir", str(lib_dir), "--diag-mode", "compact"],
                cwd=td, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30,
            )
            return cp.returncode == 0
    with ThreadPoolExecutor(max_workers=8) as pool:
        ok_flags = list(pool.map(check_record, records))
    passing = [rec for rec, ok in zip(records, ok_flags) if ok]
    rejected_original = len(records) - len(passing)
    out_path.write_text("".join(json.dumps(rec, ensure_ascii=False) + "\n" for rec in passing), encoding="utf-8", newline="\n")
    stats = {
        "path": str(out_path),
        "bytes": out_path.stat().st_size,
        "sha256": sha256_file(out_path),
        "records": len(passing),
        "source_records": len(source_records),
        "teacher_generation_attempts": generated_attempts,
        "teacher_generated_valid": len(generated_valid),
        "live_prism_checked": len(passing),
        "live_prism_passed": len(passing),
        "rejected": rejected_original,
    }
    write_json(out_dir / "distillation_manifest.json", stats)
    log(f"distilled corpus ready: {stats['records']} records ({stats['teacher_generated_valid']} teacher-generated), 100% prism check")
    return stats


def upload_hf_file(repo_id: str, repo_type: str, local_path: Path, path_in_repo: str, token: str, message: str) -> None:
    from huggingface_hub import HfApi  # type: ignore
    api = HfApi(token=token)
    api.create_repo(repo_id=repo_id, repo_type=repo_type, private=True, exist_ok=True)
    api.upload_file(
        path_or_fileobj=str(local_path),
        path_in_repo=path_in_repo,
        repo_id=repo_id,
        repo_type=repo_type,
        commit_message=message,
    )


def upload_release_bundle(
    repo_id: str,
    repo_type: str,
    out_dir: Path,
    files: list[tuple[Path, str]],
    token: str,
    message: str,
) -> dict[str, Any]:
    from huggingface_hub import HfApi  # type: ignore
    api = HfApi(token=token)
    api.create_repo(repo_id=repo_id, repo_type=repo_type, private=True, exist_ok=True)
    info_check = api.repo_info(repo_id=repo_id, repo_type=repo_type)
    if not getattr(info_check, "private", False):
        raise RuntimeError(f"refusing upload to non-private repo: {repo_id}")
    uploaded: list[dict[str, Any]] = []
    for local_path, path_in_repo in files:
        if not local_path.is_file():
            continue
        api.upload_file(
            path_or_fileobj=str(local_path),
            path_in_repo=path_in_repo,
            repo_id=repo_id,
            repo_type=repo_type,
            commit_message=message,
        )
        uploaded.append({
            "path": path_in_repo,
            "bytes": local_path.stat().st_size,
            "sha256": sha256_file(local_path),
        })
        log(f"uploaded {repo_id}:{path_in_repo} ({local_path.stat().st_size} bytes)")
    info = api.repo_info(repo_id=repo_id, repo_type=repo_type, files_metadata=True)
    remote_files = sorted([s.rfilename for s in getattr(info, "siblings", [])])
    return {"repo_id": repo_id, "repo_type": repo_type, "commit": getattr(info, "sha", ""), "uploaded": uploaded, "remote_files": remote_files}


def bundle_files_for_dir(root: Path, prefix: str = "") -> list[tuple[Path, str]]:
    items: list[tuple[Path, str]] = []
    if not root.exists():
        return items
    for path in sorted(root.rglob("*")):
        if path.is_file():
            rel = path.relative_to(root).as_posix()
            items.append((path, f"{prefix}{rel}"))
    return items


def cleanup_training_temps(out_dir: Path, model_id: str | None = None, hf_cache_dir: str | None = None) -> None:
    for name in ("sft_checkpoints", "grpo_checkpoints", "student_export_tmp", "teacher_export_tmp"):
        shutil.rmtree(out_dir / name, ignore_errors=True)
    for child in out_dir.glob("verify_tmp*"):
        shutil.rmtree(child, ignore_errors=True)
    if model_id:
        remove_hf_cache_for_model(model_id, hf_cache_dir)
    usage = shutil.disk_usage(str(out_dir if out_dir.exists() else out_dir.parent))
    log(f"cleanup complete; free disk {usage.free / GIB:.1f} GiB at {out_dir}")


def build_release_manifest(
    stage: str,
    model_id: str,
    out_dir: Path,
    sft_metrics: dict[str, Any],
    grpo_metrics: dict[str, Any] | None,
    export_manifest: dict[str, Any],
    adapter_dir: Path,
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    artifacts: list[dict[str, Any]] = []
    for quant, info in export_manifest.get("quants", {}).items():
        qpath = Path(info.get("path", ""))
        if qpath.is_file():
            artifacts.append({
                "role": f"gguf_{quant}",
                "quant": quant,
                "file": qpath.name,
                "bytes": qpath.stat().st_size,
                "sha256": sha256_file(qpath),
            })
    imatrix_info = export_manifest.get("imatrix")
    if isinstance(imatrix_info, dict):
        ipath = Path(str(imatrix_info.get("path", "")))
        if ipath.is_file():
            artifacts.append({
                "role": "imatrix",
                "file": ipath.name,
                "bytes": ipath.stat().st_size,
                "sha256": sha256_file(ipath),
            })
    adapter_files = []
    for path, rel in bundle_files_for_dir(adapter_dir, "adapter/"):
        adapter_files.append({"path": rel, "bytes": path.stat().st_size, "sha256": sha256_file(path)})
    manifest = {
        "version": VERSION,
        "stage": stage,
        "model_id": model_id,
        "created_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "sft_metrics": sft_metrics,
        "grpo_metrics": grpo_metrics or {},
        "export": export_manifest,
        "artifacts": artifacts,
        "adapter_files": adapter_files,
    }
    if extra:
        manifest.update(extra)
    return manifest


TEACHER_QUANT_EST_GIB = {"Q6_K": 25, "Q4_K_M": 19, "IQ4_XS": 17}


def run_teacher_export(
    args: Any,
    adapter_dir: Path,
    model_id: str,
    model: Any = None,
    tokenizer: Any = None,
) -> dict[str, Any]:
    """Teacher: keep LoRA adapter only; cache-safe export merges only a temporary copy."""
    out = Path(args.output_dir)
    out.mkdir(parents=True, exist_ok=True)
    manifest: dict[str, Any] = {
        "model_id": model_id,
        "adapter_dir": str(adapter_dir),
        "merged_bf16_created": False,
        "quantization_mode": args.teacher_quant_mode,
        "quants": {},
    }
    if not args.run_quantize:
        manifest["status"] = "adapter-only saved (dry-run; no merged duplicate)"
        return manifest
    convert = find_llama_tool("convert_hf_to_gguf.py", args.llama_cpp_dir)
    quantize = find_llama_tool("llama-quantize", args.llama_cpp_dir)
    imatrix_tool = find_llama_tool("llama-imatrix", args.llama_cpp_dir)
    if not convert or not quantize:
        raise RuntimeError("llama.cpp tools are required for teacher quantization")
    if not imatrix_tool:
        raise RuntimeError("llama-imatrix is required for teacher imatrix quantization")
    imatrix_corpus = _resolve_imatrix_input(args)
    if args.teacher_quant_mode == "adapter-direct":
        lora_convert = find_llama_tool("convert_lora_to_gguf.py", args.llama_cpp_dir)
        if not lora_convert:
            raise RuntimeError("convert_lora_to_gguf.py not found; use --teacher-quant-mode cache-safe")
        ensure_disk_space(out, 2 * GIB, "teacher direct adapter conversion")
        lora_out = out / "teacher-lora.gguf"
        run_checked([sys.executable, lora_convert, str(adapter_dir), "--outfile", str(lora_out)], timeout=3600)
        manifest["lora_gguf"] = str(lora_out)
        return manifest
    if args.teacher_quant_mode != "cache-safe":
        raise ValueError(f"unsupported teacher quant mode: {args.teacher_quant_mode}")
    if not args.model_cache_path:
        raise RuntimeError("--model-cache-path is required for teacher cache-safe conversion")
    if model is None or tokenizer is None:
        raise RuntimeError("cache-safe teacher export requires the trained PEFT model/tokenizer")
    temp_dir = out / "teacher_export_tmp"
    f16 = out / "teacher-f16.gguf"
    completed = False
    try:
        merged = model.merge_and_unload()
        sanitize_tied_weights(merged)
        shutil.rmtree(temp_dir, ignore_errors=True)
        remove_hf_cache_for_model(model_id, args.hf_cache_dir)
        ensure_disk_space(out, 64 * GIB, "teacher temporary merged source")
        temp_dir.mkdir(parents=True, exist_ok=True)
        merged.save_pretrained(str(temp_dir), safe_serialization=True)
        tokenizer.save_pretrained(str(temp_dir))
        try:
            import gc
            import torch  # type: ignore
            if hasattr(model, "to"):
                model.to("cpu")
            if hasattr(merged, "to"):
                merged.to("cpu")
            gc.collect()
            if torch.cuda.is_available():
                torch.cuda.empty_cache()
        except Exception as exc:
            log(f"cuda cache release skipped: {type(exc).__name__}: {exc}")
        ensure_disk_space(out, 64 * GIB, "teacher F16 GGUF conversion with temporary source")
        run_checked([sys.executable, convert, str(temp_dir), "--outfile", str(f16), "--outtype", "f16"], timeout=7200)
        shutil.rmtree(temp_dir, ignore_errors=True)
        planned = {q: TEACHER_QUANT_EST_GIB[q] * GIB for q in TEACHER_QUANT_TYPES}
        remaining = sum(planned.values())
        ensure_disk_space(out, remaining + 4 * GIB, "teacher imatrix and quantized exports cumulative")
        imatrix = out / "teacher-imatrix.dat"
        if imatrix_corpus is not None:
            imatrix_text = prepare_imatrix_text(
                imatrix_corpus, out / "teacher-imatrix.txt",
                getattr(args, "imatrix_max_examples", 500), _parse_imatrix_profiles(args),
            )
        else:
            imatrix_text = out / "teacher-imatrix.txt"
            imatrix_text.write_text("Prism-IR S&W:GB\n", encoding="utf-8")
        run_checked([imatrix_tool, "-ngl", "99", "-m", str(f16), "-f", str(imatrix_text), "-o", str(imatrix)], timeout=7200)
        manifest["imatrix"] = {"path": str(imatrix), "bytes": imatrix.stat().st_size if imatrix.exists() else 0, "sha256": sha256_file(imatrix) if imatrix.exists() else ""}
        for quant in TEACHER_QUANT_TYPES:
            qpath = out / f"teacher-{quant}.gguf"
            ensure_disk_space(out, remaining, f"teacher quant {quant} cumulative")
            cmd = [quantize]
            if imatrix.exists():
                cmd += ["--imatrix", str(imatrix)]
            cmd += [str(f16), str(qpath), quant]
            run_checked(cmd, timeout=7200)
            manifest["quants"][quant] = {"path": str(qpath), "file": qpath.name, "bytes": qpath.stat().st_size, "sha256": sha256_file(qpath) if qpath.exists() else ""}
            remaining = max(0, remaining - planned[quant])
        completed = True
        return manifest
    finally:
        shutil.rmtree(temp_dir, ignore_errors=True)
        if completed and f16.exists():
            f16.unlink(missing_ok=True)


def cmd_verify(args: Any) -> int:
    corpus = uv_corpus.resolve_input_file(
        uv_corpus.SFT_FILENAME, explicit=args.corpus,
        repo_root_path=Path(__file__).resolve().parent.parent,
        env_var="PRISM_CORPUS", allow_download=False,
    )
    record = None
    with corpus.open("r", encoding="utf-8") as fh:
        for line in fh:
            if not line.strip():
                continue
            rec = json.loads(line)
            if args.sample_id and rec.get("id") != args.sample_id:
                continue
            if rec.get("profile") in ("v10", "sw-gb"):
                record = rec
                break
    if record is None:
        raise RuntimeError(f"no v10/sw-gb example found in {corpus} (sample id: {args.sample_id})")
    res = verify_with_prism_and_rustc(record, args.prism_bin, args.lib_dir)
    print(json.dumps(res, ensure_ascii=False, indent=2))
    return 0 if res.get("ok") else 1


def positive_int(value: str) -> int:
    try:
        n = int(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError("expected a positive integer") from exc
    if n < 1:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return n


def _write_manifests(manifest: dict[str, Any], out_dir: Path, manifest_name: str) -> Path:
    manifest_path = out_dir / manifest_name
    write_json(manifest_path, manifest)
    write_json(out_dir / "train_manifest.json", manifest)
    write_json(out_dir / "MANIFEST.json", manifest)
    return manifest_path


def build_parser() -> argparse.ArgumentParser:
    repo = Path(__file__).resolve().parent.parent
    p = argparse.ArgumentParser(description="Spectrum UV cascade training on the 5325 corpus (Hybrid-Thinking + GRPO)")
    p.add_argument("--mode", choices=("train", "contract-check"), default="train")
    p.add_argument("--stage", choices=("student", "teacher", "both", "verify"), default="student")
    p.add_argument("--model", default=None, help="Override stage base model id / local checkpoint directory")
    p.add_argument("--init-adapter", default=None, help="Continue from a v1 PEFT adapter directory or HF repo")
    p.add_argument("--student-init-adapter", default=None)
    p.add_argument("--teacher-init-adapter", default=None)
    p.add_argument("--corpus", default=f"corpus/{uv_corpus.SFT_FILENAME}", help="SFT corpus JSONL (default: 5325 records)")
    p.add_argument("--corpus-repo-id", default=uv_corpus.CORPUS_REPO_ID)
    p.add_argument("--corpus-sha256", default=uv_corpus.EXPECTED_CORPUS_SHA256)
    p.add_argument("--no-corpus-download", action="store_true")
    p.add_argument("--dedup-max-jaccard", type=float, default=0.45)
    p.add_argument("--tasks", default=None, help="Benchmark tasks JSONL for Jaccard dedup")
    p.add_argument("--grpo-file", default=f"corpus/{uv_corpus.GRPO_FILENAME}", help="600-prompt GRPO JSONL")
    p.add_argument("--grpo-source", choices=("combined", "grpo600", "corpus5325"), default="combined")
    p.add_argument("--grpo-temperature", type=float, default=None)
    p.add_argument("--grpo-top-p", type=float, default=None)
    p.add_argument("--grpo-top-k", type=int, default=None)
    p.add_argument("--grpo-max-completion-length", type=positive_int, default=None)
    p.add_argument("--output-dir", default=None, help="Output directory (defaults per stage under artifacts/)")
    p.add_argument("--prism-bin", default=str(repo / "target" / "release" / ("prism.exe" if os.name == "nt" else "prism")))
    p.add_argument("--lib-dir", default=str(repo / "stdlib"))
    p.add_argument("--sample-id", default=None, help="Record id for --stage verify")
    p.add_argument("--sft-steps", type=int, default=800)
    p.add_argument("--grpo-steps", type=int, default=120)
    p.add_argument("--max-length", type=int, default=3072)
    p.add_argument("--max-examples", type=positive_int, default=None)
    p.add_argument("--attn-implementation", default="auto", choices=("auto", "flash_attention_2", "sdpa", "eager"))
    p.add_argument("--hf-cache-dir", default=None)
    p.add_argument("--llama-cpp-dir", default=None)
    p.add_argument("--imatrix-corpus", default=f"corpus/{uv_corpus.SFT_FILENAME}")
    p.add_argument("--imatrix-max-examples", type=positive_int, default=500)
    p.add_argument("--imatrix-profiles", default="sw-gb,v10")
    p.add_argument("--run-quantize", action=argparse.BooleanOptionalAction, default=True, help="Run llama.cpp conversion/quantization after training")
    p.add_argument("--teacher-quant-mode", choices=("adapter-direct", "cache-safe"), default="cache-safe")
    p.add_argument("--model-cache-path", default=None, help="Local HF snapshot path for teacher cache-safe quantize")
    p.add_argument("--skip-grpo", action="store_true", help="Skip GRPO after SFT")
    p.add_argument("--distill-samples", type=positive_int, default=8, help="Teacher prompts to generate for distillation")
    p.add_argument("--hf-repo-id", default=None, help="Teacher model repo id (defaults to HF_TEACHER_REPO_ID/HF_REPO_ID)")
    p.add_argument("--hf-dataset-repo-id", default=None, help="Dataset repo id (defaults to HF_DATASET_REPO_ID)")
    p.add_argument("--hf-student-repo-id", default=None, help="Student model repo id (defaults to HF_STUDENT_REPO_ID)")
    p.add_argument("--no-upload", action="store_true", help="Skip Hugging Face upload (local artifacts only)")
    return p


def _read_metrics(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}


def _stage_output_dir(base_args: Any, stage: str) -> Path:
    if getattr(base_args, "output_dir", None):
        root = Path(base_args.output_dir)
        return root / stage if getattr(base_args, "_both", False) else root
    return Path("artifacts/uv_wou_32b" if stage == "teacher" else "artifacts/uv_a_swgb_3b")


def _manifest_upload_files(args: Any, out: Path, export_manifest: dict[str, Any], final_adapter: Path, manifest_path: Path) -> list[tuple[Path, str]]:
    files: list[tuple[Path, str]] = []
    for _quant, info in export_manifest.get("quants", {}).items():
        qpath = Path(info.get("path", ""))
        if qpath.is_file():
            files.append((qpath, qpath.name))
    imatrix = export_manifest.get("imatrix")
    if isinstance(imatrix, dict) and imatrix.get("path"):
        ipath = Path(str(imatrix["path"]))
        if ipath.is_file():
            files.append((ipath, ipath.name))
    files.extend(bundle_files_for_dir(final_adapter, "adapter/"))
    files.append((manifest_path, manifest_path.name))
    unified = out / "MANIFEST.json"
    if unified.is_file():
        files.append((unified, "MANIFEST.json"))
    # Deduplicate identical upload targets.
    seen: set[str] = set()
    unique: list[tuple[Path, str]] = []
    for local_path, rel in files:
        if rel in seen or not local_path.is_file():
            continue
        seen.add(rel)
        unique.append((local_path, rel))
    del args
    return unique


def _run_training_stage(base_args: Any, stage: str) -> int:
    args = argparse.Namespace(**vars(base_args))
    args.stage = stage
    args._both = bool(getattr(base_args, "_both", False))
    args.output_dir = str(_stage_output_dir(base_args, stage))
    if stage == "student":
        args.init_adapter = getattr(base_args, "student_init_adapter", None) or getattr(base_args, "init_adapter", None)
    else:
        args.init_adapter = getattr(base_args, "teacher_init_adapter", None) or getattr(base_args, "init_adapter", None)
    out = Path(args.output_dir)
    out.mkdir(parents=True, exist_ok=True)
    total_started = time.time()
    sft_started = time.time()
    adapter_dir, model, tokenizer = run_sft_stage(args, stage)
    sft_sec = round(time.time() - sft_started, 3)
    model_id = args.model or (STUDENT_MODEL if stage == "student" else TEACHER_MODELS[0])
    sft_metrics = _read_metrics(out / "sft_metrics.json")
    grpo_metrics: dict[str, Any] = {}
    grpo_sec = 0.0
    final_adapter = out / "final_adapter"
    if not args.skip_grpo:
        grpo_started = time.time()
        grpo_metrics = run_grpo_stage(args, stage, adapter_dir, model, tokenizer)
        grpo_sec = round(time.time() - grpo_started, 3)
        save_adapter_only(None, model, tokenizer, final_adapter, stage)
    else:
        final_adapter = adapter_dir
    distill_stats: dict[str, Any] = {}
    distill_sec = 0.0
    if stage == "teacher":
        if not args.model_cache_path:
            args.model_cache_path = str(resolve_hf_cache_dir(args.hf_cache_dir) / ("models--" + model_id.replace("/", "--")))
        distill_started = time.time()
        distill_stats = generate_distilled_corpus(args, model, tokenizer, out)
        distill_sec = round(time.time() - distill_started, 3)
        export_started = time.time()
        export_manifest = run_teacher_export(args, final_adapter, model_id, model, tokenizer)
        export_sec = round(time.time() - export_started, 3)
    else:
        export_started = time.time()
        export_manifest = export_student_quants(args, final_adapter, model, tokenizer, model_id)
        export_sec = round(time.time() - export_started, 3)
    corpus_stats = getattr(args, "_corpus_stats", {})
    sampling = resolve_grpo_sampling(args, stage)
    corpus_for_manifest = {
        "path": corpus_stats.get("path", ""),
        "sha256": corpus_stats.get("sha256", ""),
        "records": corpus_stats.get("records", 0),
        "records_raw": corpus_stats.get("records_raw", 0),
        "records_dropped_dedup": corpus_stats.get("records_dropped_dedup", 0),
        "max_jaccard": corpus_stats.get("max_jaccard", 0.0),
        "think_mode": corpus_stats.get("think_mode_normalized", {}),
        "tool_records": corpus_stats.get("tool_records", 0),
    }
    extra: dict[str, Any] = {
        "timings": {
            "sft_sec": sft_sec, "grpo_sec": grpo_sec, "distill_sec": distill_sec,
            "export_sec": export_sec, "total_sec": round(time.time() - total_started, 3),
        },
        "grpo_prompts_file": str(args.grpo_file),
        "grpo_source": getattr(args, "grpo_source", "combined"),
        "grpo_sampling": sampling,
        "sft_steps_requested": args.sft_steps,
        "grpo_steps_requested": args.grpo_steps,
        "imatrix_max_examples": args.imatrix_max_examples,
        "imatrix_profiles": list(_parse_imatrix_profiles(args)),
        "init_adapter": str(args.init_adapter) if args.init_adapter else None,
        "corpus": corpus_for_manifest,
        "export_plan": uv_export.export_plan(stage, corpus_stats, getattr(args, "imatrix_max_examples", 500)),
        "manifest_schema": "prism-uv-swbg-manifest/1.0",
    }
    if stage == "teacher":
        extra["distillation"] = distill_stats
        extra["hf_repo_id"] = args.hf_repo_id or os.environ.get("HF_TEACHER_REPO_ID") or os.environ.get("HF_REPO_ID") or uv_export.TEACHER_HF_REPO
        extra["hf_dataset_repo_id"] = args.hf_dataset_repo_id or os.environ.get("HF_DATASET_REPO_ID") or uv_export.DATASET_HF_REPO
        extra["note"] = "teacher keeps LoRA adapter only; cache-safe export merges only temporary copies"
    else:
        extra["hf_repo_id"] = args.hf_student_repo_id or os.environ.get("HF_STUDENT_REPO_ID") or uv_export.STUDENT_HF_REPO
    manifest = build_release_manifest(
        stage, model_id, out, sft_metrics, grpo_metrics, export_manifest, final_adapter, extra=extra
    )
    manifest_name = "teacher_release_manifest.json" if stage == "teacher" else "student_release_manifest.json"
    manifest_path = _write_manifests(manifest, out, manifest_name)
    if not args.no_upload:
        token = os.environ.get("HF_TOKEN", "")
        if not token:
            raise RuntimeError("HF_TOKEN is required for upload (set it or pass --no-upload)")
        files = _manifest_upload_files(args, out, export_manifest, final_adapter, manifest_path)
        if stage == "teacher":
            model_upload = upload_release_bundle(
                manifest["hf_repo_id"], "model", out, files, token,
                f"Publish UV S&W:GB WoU teacher release ({VERSION})",
            )
            dataset_upload = upload_release_bundle(
                manifest["hf_dataset_repo_id"], "dataset", out,
                [(Path(distill_stats["path"]), "distilled_sft.jsonl")], token,
                f"Add compiler-verified UV S&W:GB teacher distillation corpus ({VERSION})",
            )
            manifest["upload"] = {"model": model_upload, "dataset": dataset_upload}
            manifest_path = _write_manifests(manifest, out, manifest_name)
            upload_hf_file(manifest["hf_repo_id"], "model", manifest_path, manifest_name, token, "Update teacher release manifest")
            upload_hf_file(manifest["hf_repo_id"], "model", out / "MANIFEST.json", "MANIFEST.json", token, "Update teacher MANIFEST.json")
            log(f"teacher upload complete: {manifest['hf_repo_id']} -> {model_upload.get('commit')}; dataset -> {dataset_upload.get('commit')}")
        else:
            model_upload = upload_release_bundle(
                manifest["hf_repo_id"], "model", out, files, token,
                f"Publish UV S&W:GB UV-A 3B student release ({VERSION})",
            )
            manifest["upload"] = {"model": model_upload}
            manifest_path = _write_manifests(manifest, out, manifest_name)
            upload_hf_file(manifest["hf_repo_id"], "model", manifest_path, manifest_name, token, "Update student release manifest")
            upload_hf_file(manifest["hf_repo_id"], "model", out / "MANIFEST.json", "MANIFEST.json", token, "Update student MANIFEST.json")
            log(f"student upload complete: {manifest['hf_repo_id']} -> {model_upload.get('commit')}")
    cleanup_training_temps(out, model_id, args.hf_cache_dir)
    manifest["timings"]["total_sec"] = round(time.time() - total_started, 3)
    _write_manifests(manifest, out, manifest_name)
    log(f"completed {stage}; manifest: {out / manifest_name}; total {manifest['timings']['total_sec']}s")
    return 0


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.mode == "contract-check":
            return uv_contract.run_contract_check(args)
        if args.stage == "verify":
            return cmd_verify(args)
        args._both = args.stage == "both"
        stages = ["student", "teacher"] if args._both else [args.stage]
        ensure_corpus_loaded(args)
        for index, stage in enumerate(stages):
            rc = _run_training_stage(args, stage)
            if rc != 0:
                return rc
            if index + 1 < len(stages):
                log("releasing GPU/model between stages")
                import gc
                gc.collect()
                try:
                    import torch  # type: ignore
                    if torch.cuda.is_available():
                        torch.cuda.empty_cache()
                except Exception:
                    pass
        return 0
    except Exception as exc:
        print(f"ERROR: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
