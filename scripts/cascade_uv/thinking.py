"""Hybrid-Thinking normalize / extract helpers for the 5325-record corpus."""
from __future__ import annotations

import re
from typing import Any

THINK_OPEN = "<" + "think>"
THINK_CLOSE = "</" + "think>"
MAX_THINK_CHARS = 1600

_THINK_RE = re.compile(
    r"^\s*" + re.escape(THINK_OPEN) + r"(.*?)" + re.escape(THINK_CLOSE) + r"\s*(.*)$",
    re.DOTALL,
)


def parse_record_think(record: dict[str, Any]) -> dict[str, str]:
    """Return canonical {mode, thinking, answer} for one corpus record.

    Explicit think_mode on/off is honored. Legacy records without think_mode
    default to off (empty think block) and keep their original answer/comments.
    """
    mode = record.get("think_mode")
    if mode is None:
        mode = "off"
    if mode not in ("on", "off"):
        raise ValueError(f"record {record.get('id')}: unsupported think_mode {mode!r}")
    response = str(record.get("response", ""))
    if not response.strip():
        raise ValueError(f"record {record.get('id')}: empty response")
    match = _THINK_RE.match(response)
    if match:
        thinking = match.group(1).strip()
        answer = match.group(2).strip()
        if mode == "on":
            if not thinking:
                raise ValueError(f"record {record.get('id')}: think_mode=on requires a non-empty think block")
            if len(thinking) > MAX_THINK_CHARS:
                raise ValueError(
                    f"record {record.get('id')}: think block too long ({len(thinking)} > {MAX_THINK_CHARS} chars)"
                )
        else:
            if thinking:
                raise ValueError(f"record {record.get('id')}: think_mode=off requires an empty think block")
    else:
        if THINK_CLOSE in response:
            raise ValueError(f"record {record.get('id')}: stray closing think tag without opening tag")
        if mode == "on":
            raise ValueError(f"record {record.get('id')}: think_mode=on response lacks think block")
        if THINK_OPEN in response:
            raise ValueError(f"record {record.get('id')}: unclosed think block")
        thinking = ""
        answer = response.strip()
    if not answer:
        raise ValueError(f"record {record.get('id')}: response has no answer after think block")
    return {"mode": mode, "thinking": thinking, "answer": answer}


def format_completion(mode: str, thinking: str, answer: str) -> str:
    """Canonical assistant completion text used by fallback serializers."""
    if mode == "on":
        return f"{THINK_OPEN}\n{thinking}\n{THINK_CLOSE}\n{answer}\n"
    return f"{THINK_OPEN}{THINK_CLOSE}\n{answer}\n"


def extract_prism_code(text: str) -> str:
    """Extract the Prism-IR source/answer from mixed prose/fences/think text."""
    raw = (text or "").strip()
    fence = re.search(r"```(?:prism-ir|prism|lisp|scheme)?\s*(.*?)```", raw, flags=re.DOTALL | re.IGNORECASE)
    if fence:
        raw = fence.group(1).strip()
    elif THINK_CLOSE in raw:
        raw = raw.split(THINK_CLOSE)[-1].strip()
    lines = raw.splitlines()
    start = 0
    for i, line in enumerate(lines):
        if line.lstrip().startswith((";", "(")):
            start = i
            break
    out = "\n".join(lines[start:]).strip()
    return out + ("\n" if out else "")


def record_answer_code(record: dict[str, Any]) -> str:
    parsed = parse_record_think(record)
    return extract_prism_code(parsed["answer"])
