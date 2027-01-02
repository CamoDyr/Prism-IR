"""Hybrid-Thinking SFT message rendering and completion-only tokenization."""
from __future__ import annotations

import json
from typing import Any

from . import thinking
from . import tool_schema


def record_messages(record: dict[str, Any], system_prompt: str) -> tuple[list[dict[str, Any]], list[dict[str, Any]] | None]:
    parsed = thinking.parse_record_think(record)
    messages: list[dict[str, Any]] = [
        {"role": "system", "content": system_prompt},
        {"role": "user", "content": str(record.get("task", ""))},
    ]
    tools: list[dict[str, Any]] | None = None
    if record.get("steps"):
        tools = tool_schema.tools_payload()
        trajectory = tool_schema.tool_call_messages(record, parsed["thinking"], parsed["answer"])
        if trajectory and trajectory[-1].get("role") == "assistant":
            trajectory[-1].pop("reasoning_content", None)
        messages.extend(trajectory)
    else:
        messages.append({
            "role": "assistant",
            "content": parsed["answer"],
            "reasoning_content": parsed["thinking"],
        })
    return messages, tools


def _has_tools(rendered: str, tools: list[dict[str, Any]] | None) -> bool:
    if not tools:
        return True
    return any(t.get("function", {}).get("name", "") in rendered for t in tools)


def _prepare_native_messages(tokenizer: Any, messages: list[dict[str, Any]]) -> list[dict[str, Any]]:
    template = str(getattr(tokenizer, "chat_template", "") or "")
    supports_reasoning = "reasoning_content" in template
    wants_mapping_args = "arguments is mapping" in template
    prepared: list[dict[str, Any]] = []
    for msg in messages:
        copy = dict(msg)
        if copy.get("role") == "assistant" and copy.get("tool_calls") and wants_mapping_args:
            new_calls: list[Any] = []
            for tc in copy["tool_calls"]:
                if not isinstance(tc, dict):
                    new_calls.append(tc)
                    continue
                tc2 = dict(tc)
                fn = tc2.get("function")
                if isinstance(fn, dict) and isinstance(fn.get("arguments"), str):
                    try:
                        parsed = json.loads(fn["arguments"])
                    except Exception:
                        parsed = None
                    if isinstance(parsed, dict):
                        fn2 = dict(fn)
                        fn2["arguments"] = parsed
                        tc2["function"] = fn2
                new_calls.append(tc2)
            copy["tool_calls"] = new_calls
        if copy.get("role") == "assistant" and "reasoning_content" in copy and not supports_reasoning:
            think = str(copy.pop("reasoning_content") or "")
            block = (
                f"{thinking.THINK_OPEN}\n{think}\n{thinking.THINK_CLOSE}\n"
                if think else f"{thinking.THINK_OPEN}{thinking.THINK_CLOSE}\n"
            )
            copy["content"] = block + str(copy.get("content", ""))
        prepared.append(copy)
    return prepared


def fallback_render(messages: list[dict[str, Any]], tools: list[dict[str, Any]] | None = None) -> str:
    """Deterministic ChatML/tool fallback used when a tokenizer lacks native tools support."""
    out: list[str] = []
    tools_block = ""
    if tools:
        tools_block = "\n<tools>\n" + json.dumps(tools, ensure_ascii=False, separators=(",", ":")) + "\n</tools>"
    for index, msg in enumerate(messages):
        role = str(msg.get("role", ""))
        content = str(msg.get("content") or "")
        if role == "system":
            out.append(f"<|im_start|>system\n{content}{tools_block}<|im_end|>\n")
        elif role == "user":
            out.append(f"<|im_start|>user\n{content}<|im_end|>\n")
        elif role == "assistant":
            if "reasoning_content" in msg:
                think = str(msg.get("reasoning_content") or "")
                if think:
                    content = f"{thinking.THINK_OPEN}\n{think}\n{thinking.THINK_CLOSE}\n{content}"
                else:
                    content = f"{thinking.THINK_OPEN}{thinking.THINK_CLOSE}\n{content}"
            if msg.get("tool_calls"):
                content += "\n<tool_calls>\n" + json.dumps(
                    msg["tool_calls"], ensure_ascii=False, separators=(",", ":")
                ) + "\n</tool_calls>"
            out.append(f"<|im_start|>assistant\n{content}<|im_end|>\n")
        elif role == "tool":
            call_id = str(msg.get("tool_call_id") or "")
            out.append(
                f"<|im_start|>tool\n<tool_call_id>{call_id}</tool_call_id>\n"
                f"<tool_response>\n{content}\n</tool_response><|im_end|>\n"
            )
        else:
            out.append(f"<|im_start|>{role}\n{content}<|im_end|>\n")
    if tools and not any(m.get("role") == "system" for m in messages):
        out.insert(0, f"<|im_start|>system{tools_block}<|im_end|>\n")
    return "".join(out)


def render_with_mode(
    tokenizer: Any,
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]] | None,
    native: bool,
) -> str:
    if native:
        prepared = _prepare_native_messages(tokenizer, messages)
        kwargs: dict[str, Any] = {"tokenize": False, "add_generation_prompt": False}
        if tools:
            kwargs["tools"] = tools
        try:
            rendered = tokenizer.apply_chat_template(prepared, **kwargs)
            if isinstance(rendered, str) and _has_tools(rendered, tools):
                return rendered
        except TypeError:
            pass
    return fallback_render(messages, tools)


def _choose_native(tokenizer: Any, messages: list[dict[str, Any]], tools: list[dict[str, Any]] | None) -> bool:
    if not hasattr(tokenizer, "apply_chat_template"):
        return False
    native_text = render_with_mode(tokenizer, messages, tools, native=True)
    fallback_text = fallback_render(messages, tools)
    # Accept native only when it really used the template (not silently equal to fallback).
    if not native_text or native_text == fallback_text:
        return False
    prev = ""
    for i in range(1, len(messages) + 1):
        cur = render_with_mode(tokenizer, messages[:i], tools, native=True)
        if not cur or not cur.startswith(prev):
            return False
        prev = cur
    full = render_with_mode(tokenizer, messages, tools, native=True)
    return prev == full and bool(full)


def _tokenize(tokenizer: Any, text: str, with_offsets: bool = False) -> dict[str, Any]:
    kwargs: dict[str, Any] = {"add_special_tokens": False}
    if with_offsets:
        kwargs["return_offsets_mapping"] = True
    try:
        enc = tokenizer(text, **kwargs)
    except TypeError:
        enc = tokenizer(text, add_special_tokens=False)
    ids = list(enc.get("input_ids", []))
    return {"input_ids": ids, "offset_mapping": enc.get("offset_mapping")}


def tokenize_messages_example(
    tokenizer: Any,
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]] | None = None,
    max_length: int | None = None,
) -> dict[str, list[int]]:
    native = _choose_native(tokenizer, messages, tools)
    if not native:
        # Fallback rendering is per-message; prefix renders give exact char spans.
        spans: list[tuple[int, int, str]] = []
        prev = fallback_render([], tools)
        for i in range(1, len(messages) + 1):
            cur = fallback_render(messages[:i], tools)
            spans.append((len(prev), len(cur), str(messages[i - 1].get("role", ""))))
            prev = cur
        full_text = prev
    else:
        full_text = render_with_mode(tokenizer, messages, tools, native=True)
        spans = []
        prev = ""
        for i in range(1, len(messages) + 1):
            cur = render_with_mode(tokenizer, messages[:i], tools, native=True)
            spans.append((len(prev), len(cur), str(messages[i - 1].get("role", ""))))
            prev = cur
    full_enc = _tokenize(tokenizer, full_text, with_offsets=True)
    full_ids = full_enc["input_ids"]
    labels = [-100] * len(full_ids)
    offsets = full_enc.get("offset_mapping")
    assistant_spans = [(s, e) for s, e, role in spans if role == "assistant"]
    if offsets and len(offsets) == len(full_ids):
        for idx, (start, end) in enumerate(offsets):
            if end <= start:
                continue
            for s, e in assistant_spans:
                if start < e and end > s:
                    labels[idx] = full_ids[idx]
                    break
    else:
        # Token-prefix fallback for tokenizers without offset mapping.
        for s, e, role in spans:
            if role != "assistant":
                continue
            start_ids = _tokenize(tokenizer, full_text[:s]).get("input_ids", [])
            end_ids = _tokenize(tokenizer, full_text[:e]).get("input_ids", [])
            common_start = 0
            while common_start < min(len(start_ids), len(full_ids)) and start_ids[common_start] == full_ids[common_start]:
                common_start += 1
            common_end = 0
            while common_end < min(len(end_ids), len(full_ids)) and end_ids[common_end] == full_ids[common_end]:
                common_end += 1
            for idx in range(common_start, common_end):
                labels[idx] = full_ids[idx]
    trainable = sum(1 for x in labels if x != -100)
    if trainable == 0:
        raise RuntimeError("tokenization produced no trainable assistant tokens")
    if max_length and len(full_ids) > max_length:
        full_ids = full_ids[:max_length]
        labels = labels[:max_length]
        if all(x == -100 for x in labels):
            raise RuntimeError(f"all assistant tokens truncated at max_length={max_length}")
    return {
        "input_ids": full_ids,
        "attention_mask": [1] * len(full_ids),
        "labels": labels,
    }


def load_sft_examples(
    tokenizer: Any,
    records: list[dict[str, Any]],
    system_prompt: str,
    limit: int | None = None,
    max_length: int | None = None,
) -> list[dict[str, list[int]]]:
    examples: list[dict[str, list[int]]] = []
    for rec in records:
        messages, tools = record_messages(rec, system_prompt)
        examples.append(tokenize_messages_example(tokenizer, messages, tools=tools, max_length=max_length))
        if limit and len(examples) >= limit:
            break
    if not examples:
        raise RuntimeError("no SFT records loaded")
    return examples


def render_generation_prompt(
    tokenizer: Any,
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]] | None = None,
) -> str:
    prepared = _prepare_native_messages(tokenizer, messages)
    kwargs: dict[str, Any] = {"tokenize": False, "add_generation_prompt": True}
    if tools:
        kwargs["tools"] = tools
    try:
        rendered = tokenizer.apply_chat_template(prepared, **kwargs)
        if isinstance(rendered, str) and _has_tools(rendered, tools):
            return rendered
    except TypeError:
        try:
            kwargs.pop("tools", None)
            rendered = tokenizer.apply_chat_template(prepared, **kwargs)
            if isinstance(rendered, str):
                return rendered
        except TypeError:
            pass
    return fallback_render(messages, tools) + "<|im_start|>assistant\n"
