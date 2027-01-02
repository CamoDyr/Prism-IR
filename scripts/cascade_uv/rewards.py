"""GRPO rewards: Hybrid-Thinking split, tool-call validation, anti-loop, Prism pipeline."""
from __future__ import annotations

import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any, Callable, Iterable

from . import thinking
from . import tool_schema

PENALTY_THINK = 0.25
PENALTY_LOOP = 0.25
PENALTY_TOOL = 0.25
_THINK_START = re.compile(r"^\s*" + re.escape(thinking.THINK_OPEN))


def normalize_completion(completion: Any) -> str:
    if isinstance(completion, str):
        return completion
    if isinstance(completion, dict):
        content = completion.get("content")
        return content if isinstance(content, str) else json.dumps(completion, ensure_ascii=False)
    if isinstance(completion, (list, tuple)):
        parts = []
        for item in completion:
            if isinstance(item, dict):
                content = item.get("content")
                if isinstance(content, str):
                    parts.append(content)
                elif content is not None:
                    parts.append(str(content))
            elif item is not None:
                parts.append(str(item))
        return "\n".join(parts)
    return str(completion or "")


def split_completion_think(text: str) -> tuple[str, str, bool]:
    """Return (thinking, answer, malformed) and strip valid think blocks cleanly."""
    raw = text or ""
    has_open = thinking.THINK_OPEN in raw
    has_close = thinking.THINK_CLOSE in raw
    if not has_open and not has_close:
        return "", raw, False
    if has_open and not has_close:
        idx = raw.find(thinking.THINK_OPEN)
        return raw[idx + len(thinking.THINK_OPEN):], raw[:idx] + raw[idx + len(thinking.THINK_OPEN):], True
    if has_close and not has_open:
        # Nanbeige chat template prefills the opening think token in the prompt, so
        # GRPO completions contain only the closing tag (thinking...). Treat it as valid.
        if raw.count(thinking.THINK_CLOSE) == 1:
            before, _, after = raw.partition(thinking.THINK_CLOSE)
            thought = before.strip()
            answer = after.strip()
            if answer:
                return thought, answer, False
            return thought, raw.replace(thinking.THINK_CLOSE, "").strip(), True
        return "", raw.replace(thinking.THINK_CLOSE, ""), True
    pattern = re.compile(re.escape(thinking.THINK_OPEN) + r"(.*?)" + re.escape(thinking.THINK_CLOSE), re.DOTALL)
    matches = list(pattern.finditer(raw))
    if len(matches) != 1:
        answer = pattern.sub("", raw)
        return "", answer, True
    match = matches[0]
    if not _THINK_START.match(raw) or raw[match.end():].strip() == "":
        # A think block must precede the answer and leave a non-empty answer.
        answer = raw[match.end():].strip()
        if answer:
            return match.group(1).strip(), answer, False
        return match.group(1).strip(), raw[:match.start()].strip(), True
    answer = raw[match.end():].strip()
    return match.group(1).strip(), answer, False


def detect_loop(text: str) -> bool:
    raw = text or ""
    if re.search(r"\n{4,}", raw):
        return True
    lines = [ln.strip() for ln in raw.splitlines() if ln.strip()]
    if len(lines) >= 8:
        counts: dict[str, int] = {}
        for ln in lines:
            counts[ln] = counts.get(ln, 0) + 1
            if counts[ln] >= 5:
                return True
    if len(raw) > 20000 and raw.count("\n") > 300:
        return True
    return False


def _parse_xml_tool_call(block: str) -> tuple[str | None, dict[str, Any], str]:
    """Parse the chat template XML tool_call format used by Nanbeige4.3-3B."""
    match = re.search(r"<function=([^>\s]+)>", block)
    if not match:
        return None, {}, "tool_call XML missing <function=...>"
    name = match.group(1)
    args: dict[str, Any] = {}
    for pm in re.finditer(r"<parameter=([^>\s]+)>(.*?)</parameter>", block, flags=re.DOTALL):
        key = pm.group(1)
        if key in args:
            return None, {}, f"duplicate XML parameter {key!r}"
        value = pm.group(2)
        if value.startswith("\n"):
            value = value[1:]
        if value.endswith("\n"):
            value = value[:-1]
        args[key] = value
    return name, args, ""


def validate_completion_tool_calls(text: str) -> tuple[bool, str]:
    """Validate any tool-call-ish blocks emitted inside a completion.

    Supports both JSON inside <tool_call> and the XML template format
    (<tool_call><function=name><parameter=key>value</parameter></function></tool_call>).
    Returns (ok, reason). Plain code without tool-call markup is valid (no calls).
    """
    raw = text or ""
    for block in re.findall(r"<tool_call>(.*?)</tool_call>", raw, flags=re.DOTALL):
        stripped = block.strip()
        if "<function=" in stripped:
            name, args, xml_err = _parse_xml_tool_call(stripped)
            if xml_err:
                return False, xml_err
            ok, err = tool_schema.validate_tool_args(str(name or ""), args)
            if not ok:
                return False, err
            continue
        try:
            obj = json.loads(stripped)
        except Exception as exc:  # noqa: BLE001
            return False, f"tool_call JSON error: {exc}"
        if not isinstance(obj, dict):
            return False, "tool_call must be an object"
        fn = obj.get("function") if isinstance(obj.get("function"), dict) else obj
        name = fn.get("name")
        args = fn.get("arguments")
        if name is None and isinstance(fn.get("tool"), str):
            return False, "legacy tool/input shape is not OpenAI tool_calls arguments"
        if not isinstance(name, str):
            return False, "tool_call missing function name"
        if isinstance(args, str):
            try:
                args = json.loads(args)
            except Exception as exc:  # noqa: BLE001
                return False, f"tool_call arguments JSON error: {exc}"
        ok, err = tool_schema.validate_tool_args(name, args)
        if not ok:
            return False, err
    for block in re.findall(r"<tool_calls>(.*?)</tool_calls>", raw, flags=re.DOTALL):
        try:
            obj = json.loads(block.strip())
        except Exception as exc:  # noqa: BLE001
            return False, f"tool_calls JSON error: {exc}"
        calls = obj if isinstance(obj, list) else [obj]
        for call in calls:
            if not isinstance(call, dict):
                return False, "tool_calls entry must be an object"
            fn = call.get("function") if isinstance(call.get("function"), dict) else call
            name = fn.get("name")
            args = fn.get("arguments")
            if isinstance(args, str):
                try:
                    args = json.loads(args)
                except Exception as exc:  # noqa: BLE001
                    return False, f"tool_calls arguments JSON error: {exc}"
            ok, err = tool_schema.validate_tool_args(str(name or ""), args)
            if not ok:
                return False, err
    return True, ""


from .compiler_verifier import find_rustc, run_prism_pipeline


def score_completion(
    completion: Any,
    profile: str,
    prism_bin: str | Path,
    lib_dir: str | Path,
    rustc: str | None = None,
    work_root: str | Path | None = None,
    run_tests: bool = True,
) -> dict[str, Any]:
    text = normalize_completion(completion)
    thought, answer, malformed_think = split_completion_think(text)
    malformed_loop = detect_loop(text)
    tool_ok, tool_reason = validate_completion_tool_calls(text)
    penalties: dict[str, float] = {}
    if malformed_think:
        penalties["think"] = -PENALTY_THINK
    if malformed_loop:
        penalties["loop"] = -PENALTY_LOOP
    if not tool_ok:
        penalties["tool_calls"] = -PENALTY_TOOL
    code = thinking.extract_prism_code(answer)
    base_reward = 0.0
    pipeline: dict[str, Any] = {}
    if not code.strip():
        pipeline = {"error": "no code extracted"}
    else:
        pipeline = run_prism_pipeline(code, profile, prism_bin, lib_dir, rustc=rustc, work_root=work_root, run_tests=run_tests)
        if pipeline.get("check"):
            base_reward = 0.25
        if pipeline.get("build"):
            base_reward = 0.50
        if pipeline.get("rustc_test"):
            base_reward = 0.75
        if run_tests and pipeline.get("tests_run"):
            base_reward = 1.0
    reward = max(-1.0, min(1.0, base_reward + sum(penalties.values())))
    return {
        "reward": round(reward, 4),
        "base_reward": base_reward,
        "penalties": penalties,
        "malformed_think": malformed_think,
        "loop": malformed_loop,
        "tool_calls_ok": tool_ok,
        "tool_calls_reason": tool_reason,
        "thought_chars": len(thought),
        "code_chars": len(code),
        "pipeline": pipeline,
        "profile": profile,
    }


def _profile_list(count: int, profile: Any, prompts: Any) -> list[str]:
    profiles: list[str] = []
    if isinstance(profile, (list, tuple)) and len(profile) == count:
        profiles = [str(x) for x in profile]
    elif isinstance(profile, str):
        profiles = [profile] * count
    elif isinstance(prompts, list) and len(prompts) == count:
        for prompt in prompts:
            if isinstance(prompt, list):
                text = "\n".join(
                    str(msg.get("content") or "")
                    for msg in prompt
                    if isinstance(msg, dict) and str(msg.get("role", "")) == "user"
                )
            elif isinstance(prompt, dict):
                text = str(prompt.get("content") or prompt.get("prompt") or "")
            else:
                text = str(prompt)
            low = text.lower()
            if "sw-gb" in low or "s&w:gb" in low:
                profiles.append("sw-gb")
            elif "v10" in low:
                profiles.append("v10")
            else:
                profiles.append("auto")
    while len(profiles) < count:
        profiles.append("auto")
    return profiles


def make_reward_function(
    prism_bin: str | Path,
    lib_dir: str | Path,
    rustc: str | None = None,
    run_tests: bool = True,
    max_workers: int = 4,
) -> Callable[..., list[float]]:
    cache: dict[tuple[str, str], float] = {}

    def reward_fn(completions: Iterable[Any], prompts: Any = None, profile: Any = None, **kwargs: Any) -> list[float]:
        del kwargs
        texts = [normalize_completion(c) for c in completions]
        profiles = _profile_list(len(texts), profile, prompts)
        keys = list(zip(profiles, texts))
        todo = [(p, t) for (p, t) in keys if (p, t) not in cache and p in ("sw-gb", "v10")]

        def work(item: tuple[str, str]) -> tuple[tuple[str, str], float]:
            prof, text = item
            try:
                res = score_completion(text, prof, prism_bin, lib_dir, rustc=rustc, run_tests=run_tests)
                val = float(res["reward"])
            except Exception:  # noqa: BLE001
                val = 0.0
            return (prof, text), val

        if todo:
            workers = max(1, min(max_workers, len(todo)))
            if workers == 1:
                for item in todo:
                    key, val = work(item)
                    cache[key] = val
            else:
                with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
                    for key, val in pool.map(work, todo):
                        cache[key] = val
        out: list[float] = []
        for prof, text in keys:
            if prof in ("sw-gb", "v10"):
                out.append(cache.get((prof, text), 0.0))
            else:
                # Fallback: grader auto-detects profile only when metadata was not supplied.
                best = -1.0
                for candidate in ("sw-gb", "v10"):
                    try:
                        val = float(score_completion(text, candidate, prism_bin, lib_dir, rustc=rustc, run_tests=run_tests)["reward"])
                    except Exception:  # noqa: BLE001
                        val = 0.0
                    best = max(best, val)
                out.append(best)
        return out

    return reward_fn


def prism_check_reward(completions: Iterable[Any], **kwargs: Any) -> list[float]:
    """Backward-compatible entry point; now uses full think/tool/compiler pipeline."""
    prism, lib_dir = kwargs.get("prism_bin"), kwargs.get("lib_dir")
    if not prism or not lib_dir:
        raise ValueError("prism_bin and lib_dir are required")
    profile = kwargs.get("profile", "auto")
    prompts = kwargs.get("prompts")
    return make_reward_function(prism, lib_dir, rustc=kwargs.get("rustc"), run_tests=bool(kwargs.get("run_tests", True)))(
        completions, prompts=prompts, profile=profile
    )
