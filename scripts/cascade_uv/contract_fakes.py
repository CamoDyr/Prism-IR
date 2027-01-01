"""Deterministic tokenizer stubs for contract-check (no transformers dependency)."""
from __future__ import annotations

import json
import re
from typing import Any

from . import thinking


class FakeTokenizer:
    """Deterministic tokenizer stub for contract-check without transformers."""
    def __init__(self, tools: bool = True, reasoning: bool = True) -> None:
        self.tools = tools
        self.reasoning = reasoning
        self.chat_template = "Fake ChatML " + ("reasoning_content " if reasoning else "") + "tools"

    def apply_chat_template(self, messages: list[dict[str, Any]], tools: Any = None, tokenize: bool = False,
                            add_generation_prompt: bool = False, **kwargs: Any) -> str:
        del tokenize, kwargs
        if tools is not None and not self.tools:
            raise TypeError("native tools are not supported by this tokenizer")
        out: list[str] = []
        tools_block = ""
        if tools:
            tools_block = "\n<tools>" + json.dumps(tools, ensure_ascii=False, separators=(",", ":")) + "</tools>"
        for msg in messages:
            role = msg.get("role")
            content = str(msg.get("content") or "")
            if role == "system":
                out.append(f"<|im_start|>system\n{content}{tools_block}<|im_end|>\n")
            elif role == "user":
                out.append(f"<|im_start|>user\n{content}<|im_end|>\n")
            elif role == "assistant":
                if self.reasoning and "reasoning_content" in msg:
                    rc = str(msg.get("reasoning_content") or "")
                    block = (
                        f"{thinking.THINK_OPEN}\n{rc}\n{thinking.THINK_CLOSE}\n"
                        if rc else f"{thinking.THINK_OPEN}{thinking.THINK_CLOSE}\n"
                    )
                    content = block + content
                if msg.get("tool_calls"):
                    content += "\n<tool_calls>" + json.dumps(msg["tool_calls"], ensure_ascii=False) + "</tool_calls>"
                out.append(f"<|im_start|>assistant\n{content}<|im_end|>\n")
            elif role == "tool":
                out.append(f"<|im_start|>tool\n<tool_response>\n{content}\n</tool_response><|im_end|>\n")
            else:
                out.append(f"<|im_start|>{role}\n{content}<|im_end|>\n")
        if add_generation_prompt:
            out.append("<|im_start|>assistant\n")
        return "".join(out)

    def __call__(self, text: str, add_special_tokens: bool = False, return_offsets_mapping: bool = False, **kwargs: Any) -> dict[str, Any]:
        del add_special_tokens, kwargs
        offsets: list[tuple[int, int]] = []
        ids: list[int] = []
        vocab: dict[str, int] = {}
        for m in re.finditer(r"\S+", text):
            tok = m.group(0)
            if tok not in vocab:
                vocab[tok] = len(vocab) + 1
            ids.append(vocab[tok])
            offsets.append((m.start(), m.end()))
        res: dict[str, Any] = {"input_ids": ids}
        if return_offsets_mapping:
            res["offset_mapping"] = offsets
        return res


