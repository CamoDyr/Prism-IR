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
import inspect
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Iterable, Sequence

VERSION = "1.0-r10"
SYSTEM_PROMPT = (
    "You are Spectrum UV, a compiler-verified Prism-IR S&W:GB assistant. "
    "Follow the requested task exactly. When emitting Prism-IR code, begin with "
    "one to three compact `; plan:` comment lines, use cap none and explicit "
    "non-trivial contracts and examples for sw-gb, and never include long hidden reasoning."
)
STUDENT_MODEL = "Nanbeige/Nanbeige4.3-3B"
TEACHER_MODELS = ("Qwen/Qwen2.5-Coder-32B-Instruct", "Qwen/Qwen3-32B")
QUANT_TYPES = ("Q8_0", "Q6_K", "Q4_K_M", "IQ4_XS")
WEIGHT_DECAY = 0.015
THINK_OPEN = "<" + "think>"
THINK_CLOSE = "</" + "think>"
TARGET_MODULES = {
    "Nanbeige/Nanbeige4.3-3B": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    "Qwen/Qwen2.5-Coder-32B-Instruct": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    "Qwen/Qwen3-32B": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
}
GIB = 1024 ** 3


def log(message: str) -> None:
    print(f"[cascade {time.strftime('%H:%M:%S')}] {message}", flush=True)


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
    response = str(record.get("response", ""))
    if profile not in ("v10", "sw-gb") or not response.strip():
        return {"ok": False, "record_id": record.get("id"), "error": "record needs profile v10/sw-gb and non-empty response"}
    prism = Path(prism_bin)
    stdlib = Path(lib_dir)
    if not prism.is_file():
        return {"ok": False, "record_id": record.get("id"), "error": f"prism binary not found: {prism}"}
    if not stdlib.is_dir():
        return {"ok": False, "record_id": record.get("id"), "error": f"stdlib dir not found: {stdlib}"}
    rustc = shutil.which("rustc")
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
    if "nanbeige" in normalized.lower() or "qwen" in normalized.lower():
        return ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"]
    raise ValueError(f"unsupported model for LoRA target_modules: {model_id}")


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
    """Tokenize one SFT example with loss masked strictly to assistant response tokens."""
    system_msg = {"role": "system", "content": SYSTEM_PROMPT}
    user_msg = {"role": "user", "content": task}
    assistant_msg = {"role": "assistant", "content": response, "reasoning_content": ""}
    prompt_text = apply_chat_template_checked(tokenizer, [system_msg, user_msg], add_generation_prompt=True)
    full_text = apply_chat_template_checked(tokenizer, [system_msg, user_msg, assistant_msg], add_generation_prompt=False)
    if prompt_text.count(THINK_OPEN) > prompt_text.count(THINK_CLOSE):
        raise RuntimeError("rendered prompt still contains an unclosed think prefix")
    prompt_ids = tokenizer(prompt_text, add_special_tokens=False)["input_ids"]
    full_ids = tokenizer(full_text, add_special_tokens=False)["input_ids"]
    if not prompt_ids or len(full_ids) <= len(prompt_ids):
        raise RuntimeError("chat template produced an empty or non-growing completion")
    prefix_ok = full_ids[:len(prompt_ids)] == prompt_ids
    if not prefix_ok:
        common = 0
        for a, b in zip(prompt_ids, full_ids):
            if a != b:
                break
            common += 1
        if common < max(0, len(prompt_ids) - 8):
            raise RuntimeError("prompt token prefix does not match full chat transcript; cannot isolate assistant tokens reliably")
        prompt_len = common
    else:
        prompt_len = len(prompt_ids)
    labels = [-100] * prompt_len + full_ids[prompt_len:]
    if all(x == -100 for x in labels):
        raise RuntimeError("completion-only masking left no trainable tokens")
    return {"input_ids": full_ids, "attention_mask": [1] * len(full_ids), "labels": labels}


def load_sft_examples(tokenizer: Any, corpus_path: str | Path, limit: int | None = None) -> list[dict[str, list[int]]]:
    examples: list[dict[str, list[int]]] = []
    with Path(corpus_path).open("r", encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            rec = json.loads(line)
            examples.append(tokenize_completion_example(tokenizer, str(rec["task"]), str(rec["response"])))
            if limit and len(examples) >= limit:
                break
    if not examples:
        raise RuntimeError(f"no SFT records loaded from {corpus_path}")
    return examples


def make_completion_collator(tokenizer: Any):
    from transformers import DataCollatorForSeq2Seq  # type: ignore
    return DataCollatorForSeq2Seq(tokenizer=tokenizer, padding=True, label_pad_token_id=-100, return_tensors="pt")


def load_tokenizer_and_model(model_id: str, attn_implementation: str, trust_remote_code: bool = True):
    import torch  # type: ignore
    from transformers import AutoModelForCausalLM, AutoTokenizer  # type: ignore
    tokenizer = AutoTokenizer.from_pretrained(model_id, trust_remote_code=trust_remote_code)
    tokenizer.padding_side = "right"
    if tokenizer.pad_token_id is None and tokenizer.eos_token_id is not None:
        tokenizer.pad_token = tokenizer.eos_token
    dtype = torch.bfloat16
    kwargs: dict[str, Any] = {
        "trust_remote_code": trust_remote_code,
        "device_map": {"": 0},
        "attn_implementation": attn_implementation,
    }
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
        "weight_decay": WEIGHT_DECAY,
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
            kwargs[key] = args.max_length if stage == "teacher" else min(args.max_length, 2048)
    return SFTConfig(**filter_kwargs(SFTConfig, kwargs))


def run_sft_stage(args: Any, stage: str) -> tuple[Path, Any, Any]:
    import torch  # type: ignore
    from trl import SFTTrainer  # type: ignore
    model_id = args.model or (STUDENT_MODEL if stage == "student" else TEACHER_MODELS[0])
    if stage == "teacher" and model_id not in TEACHER_MODELS:
        raise ValueError(f"teacher stage only supports {TEACHER_MODELS}, got {model_id}")
    if stage == "student" and model_id != STUDENT_MODEL:
        raise ValueError(f"student stage expects {STUDENT_MODEL}, got {model_id}")
    if not torch.cuda.is_available():
        raise RuntimeError("CUDA GPU is required for training")
    total_vram = torch.cuda.get_device_properties(0).total_memory
    min_vram = (20 * GIB) if stage == "student" else (78 * GIB)
    if total_vram < min_vram:
        raise RuntimeError(f"{stage} stage needs at least {min_vram / GIB:.1f} GiB VRAM, found {total_vram / GIB:.1f} GiB")
    if not torch.cuda.is_bf16_supported():
        raise RuntimeError("GPU does not support native bfloat16; refusing non-BF16 student/teacher run")
    out = Path(args.output_dir)
    base_budget = (16 * GIB) if stage == "student" else (80 * GIB)
    ensure_disk_space(out, base_budget, f"{stage} training setup")
    ensure_disk_space(args.hf_cache_dir or out, base_budget, f"{stage} HF cache/model load")
    attn = resolve_attention_implementation(args.attn_implementation)
    log(f"attention implementation: {attn}; trust_remote_code=True")
    tokenizer, base_model = load_tokenizer_and_model(model_id, attn, trust_remote_code=True)
    if stage == "student":
        probe = apply_chat_template_checked(tokenizer, [{"role": "system", "content": SYSTEM_PROMPT}, {"role": "user", "content": "hi"}], True)
        if "你是南北阁" in probe:
            raise RuntimeError("Nanbeige default system prompt leaked despite explicit system message")
    model = build_lora_model(base_model, model_id)
    examples = load_sft_examples(tokenizer, args.corpus, limit=args.max_examples)
    log(f"tokenized {len(examples)} SFT examples with completion-only labels")
    collator = make_completion_collator(tokenizer)
    config = make_sft_config(args, out / "sft_checkpoints", stage)
    trainer_kwargs = {
        "model": model,
        "args": config,
        "train_dataset": examples,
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
    adapter_dir = out / "adapter"
    save_adapter_only(trainer, model, tokenizer, adapter_dir, stage)
    return adapter_dir, model, tokenizer


def prism_check_reward(completions: Iterable[Any], **kwargs: Any) -> list[float]:
    """Live reward: run prism check --profile sw-gb on each completion."""
    prism = Path(os.environ.get("PRISM_BIN", kwargs.get("prism_bin", shutil.which("prism") or "bin/prism.exe")))
    lib_dir = Path(os.environ.get("PRISM_STDLIB", kwargs.get("lib_dir", "stdlib")))
    scores: list[float] = []
    for completion in completions:
        text = completion if isinstance(completion, str) else str(completion)
        if not text.strip():
            scores.append(0.0)
            continue
        with tempfile.TemporaryDirectory(prefix="prism_grpo_") as td:
            src = Path(td) / "candidate.prism"
            src.write_text(text, encoding="utf-8", newline="\n")
            try:
                cp = subprocess.run(
                    [str(prism), "check", src, "--profile", "sw-gb", "--lib-dir", str(lib_dir), "--diag-mode", "compact"],
                    cwd=td, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30,
                )
                scores.append(1.0 if cp.returncode == 0 else 0.0)
            except Exception:
                scores.append(0.0)
    return scores


def make_grpo_config(args: Any, out: Path) -> Any:
    from trl import GRPOConfig  # type: ignore
    kwargs: dict[str, Any] = {
        "output_dir": str(out),
        "learning_rate": 5e-6,
        "per_device_train_batch_size": 1,
        "gradient_accumulation_steps": 8,
        "num_generations": 4,
        "max_steps": args.grpo_steps,
        "logging_steps": 10,
        "save_steps": 200,
        "save_total_limit": 2,
        "bf16": True,
        "gradient_checkpointing": True,
        "report_to": "none",
        "use_vllm": False,
        "beta": 0.04,
        "temperature": 0.9,
        "max_completion_length": 512,
    }
    return GRPOConfig(**filter_kwargs(GRPOConfig, kwargs))


def run_grpo_student(args: Any, adapter_dir: Path, model: Any, tokenizer: Any) -> None:
    from datasets import Dataset  # type: ignore
    from trl import GRPOTrainer  # type: ignore
    ensure_disk_space(args.output_dir, 6 * GIB, "student GRPO")
    prompts = []
    with Path(args.grpo_file).open("r", encoding="utf-8") as fh:
        for line in fh:
            if line.strip():
                rec = json.loads(line)
                if rec.get("profile") == "sw-gb":
                    prompts.append({"prompt": str(rec["task"])})
    if not prompts:
        raise RuntimeError(f"no sw-gb GRPO prompts in {args.grpo_file}")
    dataset = Dataset.from_list(prompts)
    config = make_grpo_config(args, Path(args.output_dir) / "grpo_checkpoints")
    kwargs = {
        "model": model,
        "args": config,
        "train_dataset": dataset,
        "reward_funcs": [prism_check_reward],
        "tokenizer": tokenizer,
        "processing_class": tokenizer,
    }
    sig = inspect.signature(GRPOTrainer.__init__)
    if "tokenizer" in sig.parameters and "processing_class" in sig.parameters:
        kwargs.pop("tokenizer", None)
    trainer = GRPOTrainer(**{k: v for k, v in kwargs.items() if k in sig.parameters or k in ("reward_funcs", "train_dataset", "args", "model")})
    trainer.train()
    save_adapter_only(trainer, model, tokenizer, adapter_dir / "grpo_adapter", "student")


def find_llama_tool(name: str, llama_cpp_dir: str | None) -> str | None:
    if llama_cpp_dir:
        root = Path(llama_cpp_dir)
        for candidate in (root / name, root / "build" / "bin" / name, root / "build" / "bin" / "Release" / name):
            if candidate.is_file():
                return str(candidate)
    return shutil.which(name)


def remove_hf_cache_for_model(model_id: str, cache_dir: str | None) -> None:
    root = Path(cache_dir) if cache_dir else Path.home() / ".cache" / "huggingface" / "hub"
    slug = "models--" + model_id.replace("/", "--")
    target = root / slug
    if target.exists():
        log(f"removing HF cache snapshot for {model_id}: {target}")
        shutil.rmtree(target, ignore_errors=True)


def export_student_quants(args: Any, adapter_dir: Path, model: Any, tokenizer: Any, model_id: str) -> dict[str, Any]:
    out = Path(args.output_dir) / "quantized"
    out.mkdir(parents=True, exist_ok=True)
    ensure_disk_space(out, 28 * GIB, "student merge/convert/quantize")
    merged_dir = Path(args.output_dir) / "merged_f16_tmp"
    if args.run_quantize:
        merged = model.merge_and_unload()
        ensure_disk_space(merged_dir, 12 * GIB, "student merged export")
        merged.save_pretrained(str(merged_dir), safe_serialization=True)
        tokenizer.save_pretrained(str(merged_dir))
    manifest: dict[str, Any] = {"model_id": model_id, "quants": {}, "imatrix": None}
    convert = find_llama_tool("convert_hf_to_gguf.py", args.llama_cpp_dir)
    quantize = find_llama_tool("llama-quantize", args.llama_cpp_dir)
    imatrix_tool = find_llama_tool("llama-imatrix", args.llama_cpp_dir)
    if not args.run_quantize:
        manifest["planned_quants"] = list(QUANT_TYPES)
        manifest["status"] = "dry-run (pass --run-quantize with llama.cpp tools to execute)"
        return manifest
    if not convert or not quantize:
        raise RuntimeError("llama.cpp tools convert_hf_to_gguf.py and llama-quantize are required for --run-quantize")
    f16 = out / "student-f16.gguf"
    ensure_disk_space(out, 16 * GIB, "student F16 GGUF")
    run_checked([sys.executable, convert, merged_dir, "--outfile", f16, "--outtype", "f16"])
    ensure_disk_space(out, 20 * GIB, "student imatrix and quants")
    imatrix = out / "student-imatrix.dat"
    if imatrix_tool and Path(args.imatrix_corpus).is_file():
        run_checked([imatrix_tool, "-m", f16, "-f", args.imatrix_corpus, "-o", imatrix], timeout=3600)
        manifest["imatrix"] = str(imatrix)
    for quant in QUANT_TYPES:
        qpath = out / f"student-{quant}.gguf"
        ensure_disk_space(out, 8 * GIB, f"student quant {quant}")
        cmd = [quantize, f16, qpath, quant]
        if imatrix.exists():
            cmd += ["--imatrix", str(imatrix)]
        run_checked(cmd, timeout=3600)
        manifest["quants"][quant] = {"path": str(qpath), "bytes": qpath.stat().st_size}
    shutil.rmtree(merged_dir, ignore_errors=True)
    return manifest


def run_teacher_export(args: Any, adapter_dir: Path, model_id: str) -> dict[str, Any]:
    """Teacher: save/keep LoRA adapter only and enforce disk guards before each conversion."""
    out = Path(args.output_dir)
    ensure_disk_space(out, 72 * GIB, "teacher base/model cache")
    ensure_disk_space(out, 70 * GIB, "teacher conversion headroom without merged duplicate")
    manifest: dict[str, Any] = {
        "model_id": model_id, "adapter_dir": str(adapter_dir), "merged_bf16_created": False,
        "quantization_mode": args.teacher_quant_mode, "quants": {},
    }
    if not args.run_quantize:
        manifest["status"] = "adapter-only saved (dry-run; no merged duplicate)"
        return manifest
    convert = find_llama_tool("convert_hf_to_gguf.py", args.llama_cpp_dir)
    quantize = find_llama_tool("llama-quantize", args.llama_cpp_dir)
    if not convert or not quantize:
        raise RuntimeError("llama.cpp tools are required for teacher quantization")
    f16 = out / "teacher-f16.gguf"
    if args.teacher_quant_mode == "cache-safe":
        ensure_disk_space(out, 65 * GIB + 5 * GIB, "teacher F16 GGUF conversion")
        if not args.model_cache_path:
            raise RuntimeError("--model-cache-path is required for teacher cache-safe conversion")
        run_checked([sys.executable, convert, args.model_cache_path, "--outfile", f16, "--outtype", "f16"], timeout=7200)
        remove_hf_cache_for_model(model_id, args.hf_cache_dir)
        ensure_disk_space(out, 30 * GIB, "teacher quantize from F16")
    elif args.teacher_quant_mode == "adapter-direct":
        lora_convert = find_llama_tool("convert_lora_to_gguf.py", args.llama_cpp_dir)
        if not lora_convert:
            raise RuntimeError("convert_lora_to_gguf.py not found; use --teacher-quant-mode cache-safe")
        ensure_disk_space(out, 10 * GIB, "teacher direct adapter conversion")
        run_checked([sys.executable, lora_convert, adapter_dir, "--outfile", out / "teacher-lora.gguf"], timeout=3600)
        manifest["lora_gguf"] = str(out / "teacher-lora.gguf")
        return manifest
    else:
        raise ValueError(f"unsupported teacher quant mode: {args.teacher_quant_mode}")
    for quant in QUANT_TYPES:
        ensure_disk_space(out, 24 * GIB, f"teacher quant {quant}")
        qpath = out / f"teacher-{quant}.gguf"
        run_checked([quantize, f16, qpath, quant], timeout=7200)
        manifest["quants"][quant] = {"path": str(qpath), "bytes": qpath.stat().st_size}
    return manifest


def cmd_verify(args: Any) -> int:
    corpus = Path(args.corpus)
    record = None
    with corpus.open("r", encoding="utf-8") as fh:
        for line in fh:
            if not line.strip():
                continue
            rec = json.loads(line)
            if args.sample_id and rec.get("id") != args.sample_id:
                continue
            if rec.get("profile") == "sw-gb":
                record = rec
                if not args.sample_id or rec.get("id") == args.sample_id:
                    break
    if record is None:
        raise RuntimeError(f"no sw-gb example found in {corpus} (sample id: {args.sample_id})")
    res = verify_with_prism_and_rustc(record, args.prism_bin, args.lib_dir)
    print(json.dumps(res, ensure_ascii=False, indent=2))
    return 0 if res.get("ok") else 1


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Spectrum UV S&W:GB cascade training (student 3B / teacher 32B)")
    p.add_argument("--stage", choices=("student", "teacher", "verify"), default="student")
    p.add_argument("--model", default=None, help="Override stage model id")
    p.add_argument("--corpus", default="corpus/spectrum_uv_sft_2000.jsonl", help="SFT corpus JSONL")
    p.add_argument("--grpo-file", default="corpus/spectrum_uv_grpo_600.jsonl", help="GRPO prompts JSONL")
    p.add_argument("--output-dir", default="runs/spectrum_uv_swbg_student", help="Output directory")
    p.add_argument("--prism-bin", default=str(Path(__file__).resolve().parent.parent / "target" / "release" / "prism.exe"))
    p.add_argument("--lib-dir", default=str(Path(__file__).resolve().parent.parent / "stdlib"))
    p.add_argument("--sample-id", default=None, help="Record id for --stage verify")
    p.add_argument("--sft-steps", type=int, default=800)
    p.add_argument("--grpo-steps", type=int, default=120)
    p.add_argument("--max-length", type=int, default=2048)
    p.add_argument("--max-examples", type=int, default=None)
    p.add_argument("--attn-implementation", default="auto", choices=("auto", "flash_attention_2", "sdpa", "eager"))
    p.add_argument("--hf-cache-dir", default=None)
    p.add_argument("--llama-cpp-dir", default=None)
    p.add_argument("--imatrix-corpus", default="corpus/spectrum_uv_sft_2000.jsonl")
    p.add_argument("--run-quantize", action="store_true", help="Run llama.cpp conversion/quantization after training")
    p.add_argument("--teacher-quant-mode", choices=("adapter-direct", "cache-safe"), default="adapter-direct")
    p.add_argument("--model-cache-path", default=None, help="Local HF snapshot path for teacher cache-safe quantize")
    p.add_argument("--skip-grpo", action="store_true", help="Skip GRPO after student SFT")
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.stage == "verify":
            return cmd_verify(args)
        adapter_dir, model, tokenizer = run_sft_stage(args, args.stage)
        manifest: dict[str, Any] = {"version": VERSION, "stage": args.stage, "adapter_dir": str(adapter_dir)}
        if args.stage == "student":
            if not args.skip_grpo:
                run_grpo_student(args, adapter_dir, model, tokenizer)
                manifest["grpo"] = "completed"
            manifest["quantization"] = export_student_quants(args, adapter_dir, model, tokenizer, args.model or STUDENT_MODEL)
        else:
            manifest["quantization"] = run_teacher_export(args, adapter_dir, args.model or TEACHER_MODELS[0])
            manifest["note"] = "teacher keeps LoRA adapter only; no merged_bf16 duplicate is created"
        out_manifest = Path(args.output_dir) / "train_manifest.json"
        out_manifest.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        log(f"completed; manifest: {out_manifest}")
        return 0
    except Exception as exc:
        print(f"ERROR: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
