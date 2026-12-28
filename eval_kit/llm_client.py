#!/usr/bin/env python3
"""Minimal OpenAI-compatible client + Prism prompt/GBNF helper for eval_kit (stdlib only)."""
from __future__ import annotations

import json
import re
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any, Optional

import harness as H

THINK_OPEN = "<" + "think" + ">"
THINK_CLOSE = "</" + "think" + ">"
COMPACT_RULES = (
    "1. For every *_report function, every (example ...) MUST pass the EXACT expected_report path "
    "from the task prompt as the path argument; never template paths.\n"
    "2. Choose (example ...) arguments so the required report status/text fires; the runtime path is written.\n"
    "3. Never wrap integer arguments in (to-f64 ...) when calling i64 helpers; import aliases with unique (use ...)."
)


def load_catalog(prism_bin: Path = H.PRISM_BIN, lib_dir: Path = H.STDLIB_DIR) -> str:
    r = H.run_cmd([str(prism_bin), "catalog", "--lib-dir", str(lib_dir), "--compact"], H.ROOT, timeout=20)
    if r["exit_code"] != 0:
        raise RuntimeError(f"catalog failed: {r['stdout'] or r['stderr']}")
    return r["stdout"].strip()


def build_prompt(task: dict[str, Any], catalog: str) -> str:
    mode = str(task.get("think_mode", "off") or "off").lower()
    flag = "/think on" if mode == "on" else "/think off"
    lines = [flag, "Write a valid Prism-IR v0.4 module that solves the task."]
    if catalog:
        lines += ["Library catalog (prism catalog --lib-dir stdlib --compact):", catalog]
    lines.append("Task: " + str(task.get("task", "")).strip())
    if task.get("broken_prism"):
        diag = task.get("diagnostic") or {}
        errs = diag.get("errors") if isinstance(diag, dict) else []
        first = errs[0] if isinstance(errs, list) and errs and isinstance(errs[0], dict) else {}
        lines += [
            f"Fix ONLY the reported error: {first.get('code', 'E_CHECK')} at line {first.get('line', '?')}, col {first.get('col', '?')}.",
            "Broken Prism-IR module:", str(task["broken_prism"]).strip(),
            "Compiler message: " + str(first.get("message", ""))[:600],
            "Hint: " + str(first.get("hint", ""))[:600],
            "Strict example/import rules:\n" + COMPACT_RULES,
        ]
    elif mode == "on":
        lines.append(
            "Think first: emit a " + THINK_OPEN + "..." + THINK_CLOSE
            + " block checking pre/post contracts, exact expected_report paths and types, "
            + "then the Prism-IR module immediately after " + THINK_CLOSE + "."
        )
    lines.append("Return only the Prism-IR module.")
    return "\n".join(lines) + "\n### Prism-IR module:\n"


def extract_program(content: str) -> str:
    text = str(content or "").strip()
    if THINK_CLOSE in text:
        idx = text.rfind(THINK_CLOSE)
        text = text[idx + len(THINK_CLOSE):].strip()
    if text.startswith(("(fn ", "(use ", "(lib ")):
        return text
    match = re.search(r"```(?:lisp|scheme|clojure|prism)?\s*(.*?)```", text, flags=re.S)
    if match:
        block = match.group(1).strip()
        if block:
            return block
    positions = [p for p in (text.find("(use "), text.find("(lib "), text.find("(fn ")) if p >= 0]
    return text[min(positions):].strip() if positions else text


class TokenCounter:
    def __init__(self, tokenizer_path: str = "") -> None:
        self.tok = None
        self.method = "chars//4"
        if tokenizer_path and Path(tokenizer_path).is_file():
            try:
                from tokenizers import Tokenizer  # type: ignore
                self.tok = Tokenizer.from_file(tokenizer_path)
                self.method = "Qwen tokenizer"
            except Exception:  # noqa: BLE001
                self.tok = None
    def count(self, text: str) -> int:
        if self.tok is not None:
            return len(self.tok.encode(text, add_special_tokens=False).ids)
        return max(1, (len(text) + 3) // 4)


def call_openai_chat(
    endpoint: str,
    model: str,
    prompt: str,
    api_key: str = "",
    grammar: str = "",
    temperature: float = 0.0,
    max_tokens: int = 1024,
    timeout: float = 180.0,
) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "model": model,
        "messages": [
            {"role": "system", "content": "You are a Prism-IR compiler assistant. Follow /think flags exactly and return valid Prism-IR."},
            {"role": "user", "content": prompt},
        ],
        "temperature": temperature,
        "max_tokens": max_tokens,
        "stream": False,
    }
    if grammar:
        payload["grammar"] = grammar
    headers = {"Content-Type": "application/json", "Accept": "application/json"}
    if api_key:
        headers["Authorization"] = "Bearer " + api_key
    req = urllib.request.Request(
        endpoint, data=json.dumps(payload).encode("utf-8"), headers=headers, method="POST"
    )
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = json.loads(resp.read().decode("utf-8", errors="replace"))
        elapsed = round((time.perf_counter() - t0) * 1000, 2)
        message = ((data.get("choices") or [{}])[0].get("message") or {})
        content = str(message.get("content") or "")
        usage = data.get("usage") or {}
        return {
            "ok": True, "content": content, "latency_ms": elapsed,
            "usage": usage, "finish_reason": ((data.get("choices") or [{}])[0].get("finish_reason")),
        }
    except Exception as exc:  # noqa: BLE001
        return {
            "ok": False, "content": "", "latency_ms": round((time.perf_counter() - t0) * 1000, 2),
            "error": f"{type(exc).__name__}: {exc}"[:400], "usage": {},
        }


def load_grammar_file(path: str) -> str:
    if not path:
        return ""
    p = Path(path)
    return p.read_text(encoding="utf-8").strip() if p.is_file() else ""
