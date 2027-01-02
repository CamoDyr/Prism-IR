"""Canonical prism-mcp v1.0.0 tool schemas and mcp_multistep normalization."""
from __future__ import annotations

import json
from typing import Any

ALLOWED_TOOLS = ("prism_run", "prism_shell_step", "prism_inspect_map", "prism_undo")

# Mirrors prism-mcp 1.0.0 tools/list (verified by contract-check).
TOOL_SCHEMAS: dict[str, dict[str, Any]] = {
    "prism_run": {
        "description": "Run Prism-IR check -> explain -> compile -> sandboxed tests on inline code or a sandbox-relative file.",
        "required": [],
        "properties": {
            "code": {"type": "string"},
            "file": {"type": "string"},
            "target": {"type": "string", "enum": ["python", "rust", "rust-nostd"]},
            "lib_dir": {"type": "string"},
            "profile": {"type": "string", "enum": ["sw-gb", "v10"]},
        },
        "one_of": ["code", "file"],
    },
    "prism_shell_step": {
        "description": "Execute one (step (...)) command against the persistent sandbox shell session.",
        "required": ["step"],
        "properties": {
            "step": {"type": "string"},
            "profile": {"type": "string", "enum": ["sw-gb", "v10"]},
        },
    },
    "prism_inspect_map": {
        "description": "VibeMap: inspect a Prism-IR module (profile, functions, signatures, caps, taint, stack budget, call graph).",
        "required": ["code"],
        "properties": {
            "code": {"type": "string"},
            "format": {"type": "string", "enum": ["mermaid", "json", "html"]},
            "profile": {"type": "string", "enum": ["v09", "v10", "sw-gb", "auto"]},
        },
    },
    "prism_undo": {
        "description": "Rollback the latest sandbox backup snapshot.",
        "required": [],
        "properties": {},
    },
}


def tools_payload() -> list[dict[str, Any]]:
    """OpenAI-format tool definitions passed to chat templates / GRPO validators."""
    out = []
    for name in ALLOWED_TOOLS:
        schema = TOOL_SCHEMAS[name]
        params = {
            "type": "object",
            "properties": schema["properties"],
            "required": schema["required"],
        }
        out.append({
            "type": "function",
            "function": {"name": name, "description": schema["description"], "parameters": params},
        })
    return out


def validate_tool_args(name: str, args: Any) -> tuple[bool, str]:
    if name not in TOOL_SCHEMAS:
        return False, f"unknown tool {name!r}"
    if not isinstance(args, dict):
        return False, f"{name}: arguments must be a JSON object"
    schema = TOOL_SCHEMAS[name]
    props = schema["properties"]
    for key in args:
        if key not in props:
            return False, f"{name}: unknown argument {key!r}"
    for key in schema["required"]:
        if key not in args:
            return False, f"{name}: missing required argument {key!r}"
    for key, value in args.items():
        spec = props[key]
        if spec["type"] == "string" and not isinstance(value, str):
            return False, f"{name}.{key}: expected string"
        if "enum" in spec and value not in spec["enum"]:
            return False, f"{name}.{key}: value {value!r} not in {spec['enum']}"
    one_of = schema.get("one_of")
    if one_of:
        present = [k for k in one_of if k in args and isinstance(args.get(k), str) and args.get(k, "").strip()]
        if len(present) != 1:
            return False, f"{name}: exactly one of {one_of} must be a non-empty string"
        if "code" in args and isinstance(args["code"], str) and not args["code"].strip():
            return False, f"{name}.code: empty code"
    if name == "prism_shell_step":
        step = args.get("step", "")
        if not isinstance(step, str) or not step.lstrip().startswith("(step"):
            return False, "prism_shell_step.step: must be a (step (...)) string"
    if name == "prism_inspect_map":
        if not args.get("code", "").strip():
            return False, "prism_inspect_map.code: empty code"
    return True, ""


def canonical_json(obj: Any) -> str:
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


def canonicalize_step(record_id: str, step: dict[str, Any]) -> dict[str, Any]:
    """Normalize one corpus step {tool,input,status} to validated OpenAI tool_call data."""
    if not isinstance(step, dict):
        raise ValueError(f"record {record_id}: step must be an object")
    name = str(step.get("tool", ""))
    raw = step.get("input")
    if name == "prism_shell_step":
        if isinstance(raw, str):
            args = {"step": raw}
        elif isinstance(raw, dict):
            args = raw
        else:
            raise ValueError(f"record {record_id}: prism_shell_step input must be str/object")
    elif name == "prism_run":
        if isinstance(raw, str):
            try:
                args = json.loads(raw)
            except json.JSONDecodeError as exc:
                raise ValueError(f"record {record_id}: prism_run input is not valid JSON: {exc}") from exc
        elif isinstance(raw, dict):
            args = raw
        else:
            raise ValueError(f"record {record_id}: prism_run input must be JSON string/object")
    elif name in ("prism_inspect_map", "prism_undo"):
        if isinstance(raw, str) and raw.strip():
            try:
                args = json.loads(raw)
            except json.JSONDecodeError as exc:
                raise ValueError(f"record {record_id}: {name} input is not valid JSON: {exc}") from exc
        elif isinstance(raw, dict):
            args = raw
        else:
            args = {}
    else:
        raise ValueError(f"record {record_id}: unsupported tool {name!r}")
    ok, err = validate_tool_args(name, args)
    if not ok:
        raise ValueError(f"record {record_id}: {err}")
    args_json = canonical_json(args)
    if json.loads(args_json) != args:
        raise ValueError(f"record {record_id}: canonical JSON mismatch")
    return {
        "name": name,
        "arguments": args,
        "arguments_json": args_json,
        "status": str(step.get("status", "ok")),
    }


def canonicalize_steps(record: dict[str, Any]) -> list[dict[str, Any]]:
    steps = record.get("steps")
    if not steps:
        return []
    if not isinstance(steps, list):
        raise ValueError(f"record {record.get('id')}: steps must be a list")
    return [canonicalize_step(str(record.get("id", "?")), step) for step in steps]


def tool_call_messages(record: dict[str, Any], thinking: str, answer: str) -> list[dict[str, Any]]:
    """Build assistant tool_call / tool response messages for an mcp_multistep record."""
    steps = canonicalize_steps(record)
    messages: list[dict[str, Any]] = []
    for idx, step in enumerate(steps):
        call_id = f"call_{record.get('id', 'rec')}_{idx + 1}"
        tc = {
            "id": call_id,
            "type": "function",
            "function": {"name": step["name"], "arguments": step["arguments_json"]},
        }
        assistant: dict[str, Any] = {"role": "assistant", "content": "", "tool_calls": [tc]}
        if idx == 0:
            assistant["reasoning_content"] = thinking
        messages.append(assistant)
        messages.append({
            "role": "tool",
            "tool_call_id": call_id,
            "name": step["name"],
            "content": canonical_json({"status": step["status"]}),
        })
    messages.append({"role": "assistant", "content": answer, "reasoning_content": ""})
    return messages
