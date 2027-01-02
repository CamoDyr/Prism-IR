#!/usr/bin/env python3
"""PrismBench v1.0 MCP Arena runner (isolated prism-mcp.exe per task, up to 4 tool steps).

Tested models only receive: task condition (plus broken source/diagnostic for repair tasks),
a short SPEC_v1.0/OPENCODE_MCP summary, and the 4 real prism-mcp tools (prism_run,
prism_shell_step, prism_inspect_map, prism_undo). Reference/hidden tests and repository
sources are never sent to the model; the local judge validates captured candidates with
prismbench_v1_generate.verify_with_prism against hidden examples.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import datetime
import hashlib
import json
import os
import queue
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
DESKTOP = REPO.parent
SANDBOX_ROOT = DESKTOP / "prism_outsource_sandbox"
sys.path.insert(0, str(HERE))
import prismbench_v1_generate as gen  # noqa: E402

DEFAULT_TASKS = REPO / "benchmarks" / "prismbench_v1" / "tasks.jsonl"
DEFAULT_PRISM = SANDBOX_ROOT / "bin" / "prism.exe"
DEFAULT_PRISM_MCP = SANDBOX_ROOT / "bin" / "prism-mcp.exe"
DEFAULT_STDLIB_SRC = SANDBOX_ROOT / "stdlib"
DEFAULT_CONFIG = Path(os.environ.get("OPENCODE_CONFIG", str(Path.home() / ".config" / "opencode" / "opencode.jsonc")))
DEFAULT_OUT_JSON = SANDBOX_ROOT / "bench" / "mcp_arena_40_results.json"
DEFAULT_OUT_MD = REPO / "benchmarks" / "prismbench_v1" / "MCP_ARENA_RESULTS.md"
SINGLE_SHOT_JSON = REPO / "benchmarks" / "prismbench_v1" / "PrismBench_v1_results.json"

CATEGORIES = ("sw_gb_base", "sw_gb_compositional", "v10_files_taint", "repair_1step")
ALLOWED_TOOLS = ("prism_run", "prism_shell_step", "prism_inspect_map", "prism_undo")
PROTOCOL_VERSION = "2024-11-05"

SYSTEM_PROMPT = """You are solving a PrismBench v1.0 task through the isolated prism-mcp v1.0.0 server.
You have real MCP tools: prism_run, prism_shell_step, prism_inspect_map, prism_undo.

Prism-IR v1.0 syntax (short SPEC_v1.0 / OPENCODE_MCP summary):
- A module is a sequence of top-level forms only: (use ...), (lib ...), (fn ...). Do NOT wrap functions in (module ...). Comments are forbidden (no semicolon lines).
- Function shape: (fn name ((p T) ...) -> Ret <clauses> body). Clauses in order: exactly ONE (cap none|fs_read|fs_write), one or more (pre bool-expr), one or more (post bool-expr using result), at least two (example (p literal) ... => expected-literal), then exactly one body expression. Duplicate (cap ...) is an error. Examples use literal arguments (array-cap and b"..." literals allowed) and must not repeat identical arguments+expected.
- pre/post are pure bool expressions over parameters/result only: no function calls, no ret, no loops. If you need a helper value, compute it in the body or inline the expression.
- Expressions: literals, identifiers, (let ((x T e) ...) body), (if c then else) with exactly 3 operands, (and/or/not), arithmetic + - * /, comparisons == != < <= > >= (equality is ==, not =), (call f args...), (ret e), bounded loops (loop_bounded ((i u32|i64) start end) ((acc T) init) (max_steps N) step).
- Arrays: types (arr scalar N); constructors (array ...) and (array-cap N e1 ... eK) (K elements, 1<=N<=1024, 0<=K<=N); (len a), (get-or a idx default), (set-or a idx val) (replace if idx<len, append if idx==len, else return a unchanged), (map f a), (filter p a), (fold f init a) with named pure (cap none) callbacks f/p. Never call len on str/bytes; use bytes-len for bytes.
- Bytes: type (bytes N) with b"..." literals; (bytes-len b), (byte-at-or b idx default) returns u8.
- Casts (checked, overflow rejected): (to-u8 x) (to-u16 x) (to-u32 x) (to-u64 x) (to-i32 x) (to-i64 x) (to-f64 x).
- sw-gb (S&W:GB no_std): ONLY (cap none); no str; only (bytes N) with N literal up to 1048576 and 1-D scalar arrays (arr T N); no file I/O. Respect the 65536-byte static stack budget.
- v10: exactly one cap clause per function; capability lattice none < fs_read < fs_write. (cap fs_read) allows read-file and file-exists. (cap fs_write) allows read-file, file-exists, write-file, and append-file (it covers reads too, so do not add a second cap). write-file/append-file/file-exists return bool; read-file returns str. File paths are relative sandbox paths (no leading /, no .., no backslash). Taint isolation: never use a read-file result (directly or via let/call/if) as a file path or as an if condition that controls a write; only compare it with a literal or parameter.
- Always pass the task profile to prism_run. Use target "rust-nostd" for sw-gb; for v10 use "python" or "rust".
- Before patching a multi-function module, and after E_STACK_BUDGET, E_TAINT_*, E_CALL_DEPTH, or stdlib import/link errors, call prism_inspect_map (VibeMap) with the same profile. It returns a compact map of functions, signatures, caps, taint flow, stack budget, and call graph so you can patch the exact function without rereading the whole file.
- You have up to 4 tool-calling steps. Call prism_run to validate; if it returns compact diagnostics, fix the module and retry. Finish with the complete corrected Prism-IR module in your final assistant message (or leave it in solution.prism). Do not include markdown fences or long prose in the final answer."""


def utcnow() -> str:
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def extract_prism(text: str) -> str:
    raw = (text or "").strip()
    m = re.search(r"```(?:prism-ir|prism|lisp|scheme)?\s*(.*?)```", raw, flags=re.DOTALL | re.IGNORECASE)
    if m:
        raw = m.group(1).strip()
    lines = raw.splitlines()
    start = 0
    for i, line in enumerate(lines):
        if line.lstrip().startswith("("):
            start = i
            break
    out = "\n".join(lines[start:]).strip()
    return out + ("\n" if out else "")


def read_dotenv_key(env_path: Path) -> str:
    if env_path.is_file():
        try:
            for line in env_path.read_text(encoding="utf-8", errors="replace").splitlines():
                line = line.strip()
                if not line or line.startswith("#") or "=" not in line:
                    continue
                key, value = line.split("=", 1)
                key = key.strip()
                if key in ("POSITIONAPI_API_KEY", "OPENAI_API_KEY", "LLAMA_API_KEY", "API_KEY"):
                    val = value.strip().strip('"').strip("'")
                    if val:
                        return val
        except OSError:
            pass
    for name in ("POSITIONAPI_API_KEY", "OPENAI_API_KEY", "LLAMA_API_KEY", "API_KEY"):
        env = os.environ.get(name, "").strip()
        if env:
            return env
    return ""


def read_positionapi_key(config_path: Path) -> str:
    env = os.environ.get("POSITIONAPI_API_KEY", "").strip()
    if env:
        return env
    try:
        text = config_path.read_text(encoding="utf-8")
    except OSError:
        return ""
    m = re.search(r'"positionapi"\s*:\s*\{.*?"apiKey"\s*:\s*"([^"]+)"', text, re.S)
    return m.group(1) if m else ""


def parse_model_spec(spec: str) -> tuple[str, str]:
    if "#" in spec:
        base, variant = spec.split("#", 1)
    else:
        base, variant = spec, ""
    if "/" in base:
        base = base.split("/", 1)[1]
    return base, variant


def load_tasks(path: Path) -> list[dict[str, Any]]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def select_tasks(tasks: list[dict[str, Any]], limit: int, seed: int) -> list[dict[str, Any]]:
    if limit >= len(tasks):
        return list(tasks)
    rng = random.Random(seed)
    per = limit // len(CATEGORIES)
    rem = limit % len(CATEGORIES)
    selected: list[dict[str, Any]] = []
    for idx, cat in enumerate(CATEGORIES):
        items = [t for t in tasks if t.get("category") == cat]
        items.sort(key=lambda t: str(t.get("id", "")))
        rng.shuffle(items)
        k = min(len(items), per + (1 if idx < rem else 0))
        selected.extend(items[:k])
    return selected


def cp_run(cmd: list[str], cwd: Path, timeout: int = 60) -> tuple[int, str]:
    try:
        cp = subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True,
                            encoding="utf-8", errors="replace", timeout=timeout)
        return cp.returncode, (cp.stdout or cp.stderr or "").strip()
    except Exception as exc:  # noqa: BLE001
        return 124, f"{type(exc).__name__}: {exc}"


def compact_broken_diag(task: dict[str, Any], prism: Path, lib_dir: Path, work: Path) -> str:
    broken = task.get("broken_source") or ""
    if not broken:
        return ""
    src = work / "broken.prism"
    src.write_text(broken, encoding="utf-8", newline="\n")
    rc, out = cp_run([str(prism), "check", str(src), "--profile", str(task["profile"]),
                      "--lib-dir", str(lib_dir), "--diag-mode", "compact"], work, 40)
    return out if rc != 0 else ""


def task_prompt(task: dict[str, Any], diag: str) -> tuple[str, str]:
    user = (
        f"Profile: {task['profile']}\nTask id: {task['id']}\nCategory: {task['category']}\n"
        f"{task['task']}\n"
    )
    if task["category"] == "repair_1step":
        user += (
            "\nBroken initial module:\n" + str(task.get("broken_source", "")) +
            "\n\nReal prism check --diag-mode compact diagnostic:\n" + (diag or task.get("broken_diag", "")) +
            "\n\nReturn the corrected standalone Prism-IR module."
        )
    else:
        user += "\nUse the prism-mcp tools to validate and repair your module, then return the full Prism-IR module."
    return SYSTEM_PROMPT, user


class McpClient:
    def __init__(self, exe: Path, sandbox: Path, stdlib_src: Path):
        (sandbox / "stdlib").mkdir(parents=True, exist_ok=True)
        for f in sorted(stdlib_src.glob("*.prism")):
            shutil.copy2(f, sandbox / "stdlib" / f.name)
        self.sandbox = sandbox
        self.proc = subprocess.Popen(
            [str(exe), "--sandbox", str(sandbox), "--lib-dir", "stdlib"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, encoding="utf-8", errors="replace", bufsize=1, cwd=str(sandbox),
        )
        self.q: queue.Queue[str | None] = queue.Queue()
        self._reader = threading.Thread(target=self._read_stdout, daemon=True)
        self._reader.start()
        self._stderr_thread = threading.Thread(target=self._drain_stderr, daemon=True)
        self._stderr_thread.start()
        self._next_id = 1
        self.server_info: dict[str, Any] = {}
        self.tools: list[dict[str, Any]] = []
        self._handshake()

    def _read_stdout(self) -> None:
        try:
            assert self.proc.stdout is not None
            for line in self.proc.stdout:
                self.q.put(line)
        finally:
            self.q.put(None)

    def _drain_stderr(self) -> None:
        try:
            assert self.proc.stderr is not None
            for _line in self.proc.stderr:
                pass
        except Exception:  # noqa: BLE001
            pass

    def _send(self, obj: dict[str, Any]) -> None:
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(obj, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()

    def _recv_id(self, req_id: int, timeout: float = 120.0) -> dict[str, Any]:
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                line = self.q.get(timeout=max(0.05, deadline - time.time()))
            except queue.Empty:
                break
            if line is None:
                raise RuntimeError("MCP server closed stdout")
            try:
                msg = json.loads(line)
            except Exception:  # noqa: BLE001
                continue
            if msg.get("id") == req_id:
                if "error" in msg:
                    raise RuntimeError(f"MCP RPC error: {msg['error']}")
                return msg.get("result", {})
        raise TimeoutError(f"MCP response timeout for id={req_id}")

    def _request(self, method: str, params: dict[str, Any] | None = None, timeout: float = 120.0) -> dict[str, Any]:
        req_id = self._next_id
        self._next_id += 1
        msg: dict[str, Any] = {"jsonrpc": "2.0", "id": req_id, "method": method}
        if params is not None:
            msg["params"] = params
        self._send(msg)
        return self._recv_id(req_id, timeout)

    def _notify(self, method: str, params: dict[str, Any] | None = None) -> None:
        msg: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        self._send(msg)

    def _handshake(self) -> None:
        res = self._request("initialize", {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "prismbench-mcp-arena", "version": "1.0.0"},
        }, 30)
        self.server_info = res.get("serverInfo", {}) if isinstance(res, dict) else {}
        self._notify("notifications/initialized", {})
        tools_res = self._request("tools/list", {}, 30)
        self.tools = list(tools_res.get("tools", [])) if isinstance(tools_res, dict) else []

    def call_tool(self, name: str, arguments: dict[str, Any], timeout: float = 120.0) -> dict[str, Any]:
        res = self._request("tools/call", {"name": name, "arguments": arguments}, timeout)
        content = ""
        try:
            content = res["content"][0]["text"]
        except Exception:  # noqa: BLE001
            content = json.dumps(res, ensure_ascii=False)
        return {"is_error": bool(res.get("isError")), "text": content, "structured": res.get("structuredContent")}

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        except Exception:  # noqa: BLE001
            pass
        try:
            self.proc.terminate()
            self.proc.wait(timeout=3)
        except Exception:  # noqa: BLE001
            try:
                self.proc.kill()
            except Exception:  # noqa: BLE001
                pass


def openai_tools(mcp_tools: list[dict[str, Any]]) -> list[dict[str, Any]]:
    out = []
    for t in mcp_tools:
        name = t.get("name")
        if name not in ALLOWED_TOOLS:
            continue
        out.append({
            "type": "function",
            "function": {
                "name": name,
                "description": str(t.get("description", "")),
                "parameters": t.get("inputSchema", {"type": "object", "properties": {}}),
            },
        })
    return out


def http_chat(url: str, api_key: str, payload: dict[str, Any], timeout: int = 180) -> dict[str, Any]:
    data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    headers = {"Authorization": f"Bearer {api_key}", "Content-Type": "application/json", "Accept": "application/json"}
    last = ""
    for attempt in range(3):
        req = urllib.request.Request(url, data=data, headers=headers, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return json.loads(r.read().decode("utf-8", errors="replace"))
        except urllib.error.HTTPError as exc:
            detail = ""
            try:
                detail = exc.read().decode("utf-8", errors="replace")[:800]
            except Exception:  # noqa: BLE001
                pass
            last = f"HTTP {exc.code}: {detail}"
            if exc.code not in (429, 500, 502, 503, 504):
                break
        except Exception as exc:  # noqa: BLE001
            last = f"{type(exc).__name__}: {exc}"
        time.sleep(1.5 * (attempt + 1))
    raise RuntimeError(last or "chat request failed")


def validate_source(task: dict[str, Any], source: str, prism: Path, lib_dir: Path, rustc: str) -> dict[str, Any]:
    if not source or "(fn " not in source:
        return {"ok": False, "error": "no complete source", "error_codes": []}
    t = dict(task)
    t["id"] = f"{task['id']}_arena_{int(time.time() * 1000)}"
    work_root = Path(tempfile.mkdtemp(prefix="mcp_arena_judge_"))
    try:
        res = gen.verify_with_prism(t, source, prism, lib_dir, work_root, with_hidden=True)
        return {"ok": bool(res.get("ok")), "error": res.get("error"), "error_codes": res.get("error_codes") or []}
    except Exception as exc:  # noqa: BLE001
        return {"ok": False, "error": f"{type(exc).__name__}: {exc}", "error_codes": []}
    finally:
        shutil.rmtree(work_root, ignore_errors=True)


def sanitize_tool_calls(tool_calls: list[Any]) -> list[Any]:
    out: list[Any] = []
    for tc in tool_calls:
        try:
            tc2 = json.loads(json.dumps(tc, ensure_ascii=False))
        except Exception:  # noqa: BLE001
            continue
        fn = tc2.get("function") if isinstance(tc2, dict) else None
        if isinstance(fn, dict):
            raw = fn.get("arguments")
            valid = False
            if isinstance(raw, str):
                try:
                    json.loads(raw)
                    valid = True
                except Exception:  # noqa: BLE001
                    valid = False
            if not valid:
                fn["arguments"] = "{}"
        out.append(tc2)
    return out


def trim_messages_for_context(messages: list[dict[str, Any]]) -> bool:
    idx = next((i for i in range(2, len(messages)) if messages[i].get("role") == "assistant"), None)
    if idx is not None:
        j = idx + 1
        while j < len(messages) and messages[j].get("role") == "tool":
            j += 1
        if j > idx + 1:
            del messages[idx:j]
            return True
    for m in messages:
        if m.get("role") == "tool" and isinstance(m.get("content"), str) and len(m["content"]) > 400:
            m["content"] = m["content"][:400] + "\n...[trimmed]"
            return True
    return False


def find_candidate_in_sandbox(sandbox: Path) -> str:
    for name in ("solution.prism", "main.prism", "module.prism"):
        p = sandbox / name
        if p.is_file():
            try:
                text = p.read_text(encoding="utf-8", errors="replace")
                if "(fn " in text:
                    return text
            except OSError:
                pass
    files = sorted(sandbox.glob("*.prism"), key=lambda p: p.stat().st_mtime, reverse=True)
    for p in files:
        try:
            text = p.read_text(encoding="utf-8", errors="replace")
            if "(fn " in text:
                return text
        except OSError:
            continue
    return ""


def solve_one(task: dict[str, Any], model_spec: str, args: argparse.Namespace,
              api_key: str, prism: Path, prism_mcp: Path, stdlib_src: Path, diag: str) -> tuple[str, dict[str, Any]]:
    base_model, variant = parse_model_spec(model_spec)
    started = time.time()
    work_root = Path(tempfile.mkdtemp(prefix="mcp_arena_task_"))
    sandbox = work_root / "sandbox"
    sandbox.mkdir(parents=True)
    mcp: McpClient | None = None
    record: dict[str, Any] = {
        "id": task["id"], "category": task["category"], "profile": task["profile"],
        "model_spec": model_spec, "model": base_model, "variant": variant,
        "steps": [], "tool_calls": 0, "mcp_calls": 0, "mcp_latency_sec": 0.0,
        "model_latency_sec": 0.0, "judge_sec": 0.0, "context_trims": 0,
        "prompt_tokens": 0, "completion_tokens": 0, "model_calls": 0,
        "first_turn_clean_pass": False, "mcp_loop_pass": False, "errors": [],
    }
    first_source = ""
    final_source = ""

    def consider(src: str) -> None:
        nonlocal first_source, final_source
        s = (src or "").strip()
        if not s or "(fn " not in s:
            return
        if not first_source:
            first_source = s + "\n"
        final_source = s + "\n"

    try:
        mcp = McpClient(prism_mcp, sandbox, stdlib_src)
        record["mcp_server_version"] = mcp.server_info.get("version")
        tools = openai_tools(mcp.tools)
        system, user = task_prompt(task, diag)
        messages: list[dict[str, Any]] = [{"role": "system", "content": system}, {"role": "user", "content": user}]
        url = args.base_url.rstrip("/") + "/chat/completions"
        for step_idx in range(args.max_steps):
            payload: dict[str, Any] = {
                "model": base_model,
                "messages": messages,
                "tools": tools,
                "tool_choice": "auto",
                "temperature": args.temperature,
                "max_tokens": args.max_tokens,
                "stream": False,
            }
            if variant:
                payload["reasoning_effort"] = variant
            if args.top_p is not None:
                payload["top_p"] = args.top_p
            if args.top_k is not None:
                payload["top_k"] = args.top_k
            if args.disable_thinking:
                payload["chat_template_kwargs"] = {"enable_thinking": False}
            resp = None
            t_call = time.time()
            for retry in range(4):
                try:
                    payload["messages"] = messages
                    resp = http_chat(url, api_key, payload, timeout=args.model_timeout)
                    break
                except Exception as exc:  # noqa: BLE001
                    emsg = str(exc)
                    if ("exceeds the available context size" in emsg or "Context size has been exceeded" in emsg) and retry < 3 and trim_messages_for_context(messages):
                        record["context_trims"] = int(record.get("context_trims", 0)) + 1
                        continue
                    record["errors"].append(f"model: {type(exc).__name__}: {exc}")
                    break
            if resp is None:
                break
            call_latency = time.time() - t_call
            record["model_latency_sec"] += call_latency
            usage = resp.get("usage") or {}
            pt = int(usage.get("prompt_tokens") or 0)
            ct = int(usage.get("completion_tokens") or 0)
            record["prompt_tokens"] += pt
            record["completion_tokens"] += ct
            record["model_calls"] += 1
            choice = (resp.get("choices") or [{}])[0]
            msg = choice.get("message") or {}
            content = msg.get("content") or ""
            tool_calls = msg.get("tool_calls") or []
            assistant_msg: dict[str, Any] = {"role": "assistant", "content": content}
            if tool_calls:
                assistant_msg["tool_calls"] = sanitize_tool_calls(tool_calls)
            messages.append(assistant_msg)
            record["steps"].append({
                "step": step_idx + 1, "latency_sec": round(call_latency, 3),
                "prompt_tokens": pt, "completion_tokens": ct,
                "tool_calls": [tc.get("function", {}).get("name") for tc in tool_calls],
                "content_preview": content[:500],
            })
            if not tool_calls:
                if content.strip():
                    consider(extract_prism(content))
                break
            for tc in tool_calls:
                fn = tc.get("function") or {}
                name = fn.get("name") or ""
                raw_args = fn.get("arguments") or "{}"
                try:
                    tool_args = json.loads(raw_args) if isinstance(raw_args, str) else dict(raw_args)
                except Exception as exc:  # noqa: BLE001
                    tool_args = {}
                    record["errors"].append(f"bad tool args {name}: {exc}")
                tool_args = tool_args if isinstance(tool_args, dict) else {}
                if name == "prism_run":
                    if isinstance(tool_args.get("code"), str):
                        consider(extract_prism(tool_args["code"]))
                    elif isinstance(tool_args.get("file"), str):
                        p = sandbox / tool_args["file"]
                        if p.is_file():
                            try:
                                consider(p.read_text(encoding="utf-8", errors="replace"))
                            except OSError:
                                pass
                elif name == "prism_shell_step":
                    pass
                t_tool = time.time()
                try:
                    result = mcp.call_tool(name, tool_args, timeout=args.tool_timeout)
                except Exception as exc:  # noqa: BLE001
                    result = {"is_error": True, "text": f"{type(exc).__name__}: {exc}", "structured": None}
                tool_latency = time.time() - t_tool
                record["tool_calls"] += 1
                record["mcp_calls"] += 1
                record["mcp_latency_sec"] += tool_latency
                record["steps"][-1].setdefault("tool_latencies_sec", []).append(round(tool_latency, 3))
                content_for_model = result["text"]
                if len(content_for_model) > args.tool_output_chars:
                    content_for_model = content_for_model[:args.tool_output_chars] + "\n...[truncated]"
                messages.append({
                    "role": "tool",
                    "tool_call_id": tc.get("id") or "",
                    "name": name,
                    "content": content_for_model,
                })
                if name == "prism_run" and isinstance(tool_args.get("file"), str):
                    p = sandbox / tool_args["file"]
                    if p.is_file():
                        try:
                            t = p.read_text(encoding="utf-8", errors="replace")
                            if "(fn " in t:
                                consider(t)
                        except OSError:
                            pass
            if len(messages) > 24:
                # keep system + user + last assistant/tool exchanges under gateway token cap
                messages = messages[:2] + messages[-18:]
        record["latency_sec"] = round(time.time() - started, 3)
        # final candidate fallback: sandbox solution/main .prism file
        if not final_source:
            sb_source = find_candidate_in_sandbox(sandbox)
            if sb_source:
                consider(sb_source)
        record["first_source"] = first_source
        record["final_source"] = final_source
        judge_started = time.time()
        if first_source:
            record["first_validation"] = validate_source(task, first_source, prism, stdlib_src, args.rustc)
            record["first_turn_clean_pass"] = bool(record["first_validation"].get("ok"))
        else:
            record["first_validation"] = {"ok": False, "error": "no source proposed", "error_codes": []}
        if final_source and final_source.strip() != first_source.strip():
            record["final_validation"] = validate_source(task, final_source, prism, stdlib_src, args.rustc)
        else:
            record["final_validation"] = record.get("first_validation", {"ok": False, "error": "no source proposed"})
        record["judge_sec"] = round(time.time() - judge_started, 3)
        record["mcp_loop_pass"] = bool(record["final_validation"].get("ok"))
    except Exception as exc:  # noqa: BLE001
        record["errors"].append(f"task: {type(exc).__name__}: {exc}")
    finally:
        if mcp is not None:
            mcp.close()
        shutil.rmtree(work_root, ignore_errors=True)
    record.setdefault("latency_sec", round(time.time() - started, 3))
    record["mcp_latency_sec"] = round(record["mcp_latency_sec"], 3)
    record["model_latency_sec"] = round(record["model_latency_sec"], 3)
    record["tokens_total"] = record["prompt_tokens"] + record["completion_tokens"]
    return model_spec, record


def summarize_model(records: list[dict[str, Any]]) -> dict[str, Any]:
    def pct(n: int, d: int) -> float:
        return round(100.0 * n / d, 2) if d else 0.0

    def agg(items: list[dict[str, Any]]) -> dict[str, Any]:
        n = len(items)
        return {
            "count": n,
            "first_turn_clean_pass": sum(1 for r in items if r.get("first_turn_clean_pass")),
            "first_turn_clean_pass_pct": pct(sum(1 for r in items if r.get("first_turn_clean_pass")), n),
            "mcp_loop_pass": sum(1 for r in items if r.get("mcp_loop_pass")),
            "mcp_loop_pass_pct": pct(sum(1 for r in items if r.get("mcp_loop_pass")), n),
            "avg_mcp_calls": round(sum(r.get("mcp_calls", 0) for r in items) / n, 2) if n else 0.0,
            "avg_steps": round(sum(len(r.get("steps", [])) for r in items) / n, 2) if n else 0.0,
            "avg_latency_sec": round(sum(r.get("latency_sec", 0.0) for r in items) / n, 2) if n else 0.0,
            "avg_model_latency_sec": round(sum(r.get("model_latency_sec", 0.0) for r in items) / n, 2) if n else 0.0,
            "avg_mcp_latency_sec": round(sum(r.get("mcp_latency_sec", 0.0) for r in items) / n, 2) if n else 0.0,
            "avg_judge_sec": round(sum(r.get("judge_sec", 0.0) for r in items) / n, 2) if n else 0.0,
            "avg_prompt_tokens": round(sum(r.get("prompt_tokens", 0) for r in items) / n, 1) if n else 0.0,
            "avg_completion_tokens": round(sum(r.get("completion_tokens", 0) for r in items) / n, 1) if n else 0.0,
            "avg_tokens_total": round(sum(r.get("tokens_total", 0) for r in items) / n, 1) if n else 0.0,
        }

    summary = agg(records)
    summary["per_category"] = {cat: agg([r for r in records if r.get("category") == cat]) for cat in CATEGORIES}
    return summary


def single_shot_table() -> list[dict[str, Any]]:
    if not SINGLE_SHOT_JSON.is_file():
        return []
    doc = json.loads(SINGLE_SHOT_JSON.read_text(encoding="utf-8"))
    out = []
    labels = [("teacher-Q4_K_M", "WoU 32B Q4_K_M (single-shot)"),
              ("student-Q4_K_M", "UV-A 3B/4B-class Q4_K_M (single-shot)"),
              ("student-Q8_0", "UV-A 3B/4B-class Q8_0 (single-shot)")]
    for key, label in labels:
        info = (doc.get("models") or {}).get(key)
        if not info:
            continue
        s = info.get("summary", {})
        out.append({
            "label": label,
            "overall": {"clean_pass_at_1_pct": s.get("clean_pass_at_1_pct"), "pass_at_1_plus_repair_pct": s.get("pass_at_1_plus_repair_pct")},
            "categories": {cat: {"clean_pass_at_1_pct": s.get("per_category", {}).get(cat, {}).get("clean_pass_at_1_pct"),
                                  "pass_at_1_plus_repair_pct": s.get("per_category", {}).get(cat, {}).get("pass_at_1_plus_repair_pct")}
                           for cat in CATEGORIES},
        })
    return out


def write_markdown(doc: dict[str, Any], path: Path) -> None:
    lines = []
    lines.append("# PrismBench v1.0 MCP Arena Results\n")
    lines.append(f"- Generated: {doc['created_utc']}")
    lines.append(f"- prism-mcp.exe: {doc['prism_mcp_version']} sha256 `{doc['prism_mcp_sha256']}`")
    lines.append(f"- prism.exe: sha256 `{doc['prism_exe_sha256']}`")
    lines.append(f"- Tasks: {doc['summary']['total_tasks']} (seed={doc['seed']}, limit={doc['limit']}); up to {doc['max_steps']} tool-calling steps/task; temperature={doc['temperature']}" + (f"; top_p={doc.get('top_p')}" if doc.get('top_p') is not None else "") + (f"; top_k={doc.get('top_k')}" if doc.get('top_k') is not None else "") + "; disable_thinking=" + str(bool(doc.get('disable_thinking'))))
    if doc.get("base_url"):
        lines.append(f"- Endpoint: `{doc['base_url']}`")
    lines.append(f"- Tasks JSONL sha256: `{doc.get('tasks_sha256', '')}`")
    if doc.get("task_data_note"):
        lines.append(f"- Task-data note: {doc['task_data_note']}")
    lines.append("- Latency = wall clock per task for model + prism-mcp interaction (excludes local hidden-test judge compilation/run); MCP latency is tool execution only.")
    lines.append(f"- Task ids: {', '.join(doc['task_ids'])}\n")
    lines.append("## Overall\n")
    lines.append("| Model | Tasks | First-Turn Clean Pass@1 | MCP Loop Pass | Avg MCP calls/task | Avg steps | Avg latency (s) | Avg tokens (prompt+completion) |")
    lines.append("|---|---:|---:|---:|---:|---:|---:|---:|")
    for spec, info in doc["models"].items():
        s = info["summary"]
        lines.append(f"| {spec} | {s['count']} | {s['first_turn_clean_pass_pct']}% | {s['mcp_loop_pass_pct']}% | {s['avg_mcp_calls']} | {s['avg_steps']} | {s['avg_latency_sec']} | {s['avg_prompt_tokens']}+{s['avg_completion_tokens']} |")
    lines.append("\n## Per category (MCP Arena)\n")
    lines.append("| Model | Category | n | First-Turn Clean Pass@1 | MCP Loop Pass | Avg MCP calls | Avg latency (s) | Avg tokens |")
    lines.append("|---|---|---:|---:|---:|---:|---:|---:|")
    for spec, info in doc["models"].items():
        for cat in CATEGORIES:
            s = info["summary"]["per_category"][cat]
            lines.append(f"| {spec} | {cat} | {s['count']} | {s['first_turn_clean_pass_pct']}% | {s['mcp_loop_pass_pct']}% | {s['avg_mcp_calls']} | {s['avg_latency_sec']} | {s['avg_tokens_total']} |")
    base = doc.get("single_shot_baselines") or []
    if base:
        lines.append("\n## Comparison with single-shot PrismBench v1.0 (same category definitions)\n")
        lines.append("Single-shot baselines are from `benchmarks/prismbench_v1/PrismBench_v1_results.json` (120 tasks: 30 per category; pre-R12 compiler); MCP Arena slice is 10 per category (40 total, seed=42). MCP `First-Turn Clean Pass@1` is analogous to single-shot Clean Pass@1; `MCP Loop Pass` includes up to 4 MCP tool steps (repair via prism-mcp) and is closest to Pass@1 + 1-Step Repair.\n")
        lines.append("| Model / setting | sw_gb_base | sw_gb_compositional | v10_files_taint | repair_1step | Overall |")
        lines.append("|---|---:|---:|---:|---:|---:|")
        for info in base:
            cats = info["categories"]
            row = [f"{cats[c]['clean_pass_at_1_pct']}% / {cats[c]['pass_at_1_plus_repair_pct']}%" for c in CATEGORIES]
            lines.append(f"| {info['label']} (Clean / +Repair) | " + " | ".join(row) + f" | {info['overall']['clean_pass_at_1_pct']}% / {info['overall']['pass_at_1_plus_repair_pct']}% |")
        for spec, info in doc["models"].items():
            s = info["summary"]
            cats = s["per_category"]
            first = [f"{cats[c]['first_turn_clean_pass_pct']}%" for c in CATEGORIES]
            loop = [f"{cats[c]['mcp_loop_pass_pct']}%" for c in CATEGORIES]
            lines.append(f"| {spec} (MCP First-Turn) | " + " | ".join(first) + f" | {s['first_turn_clean_pass_pct']}% |")
            lines.append(f"| {spec} (MCP Loop) | " + " | ".join(loop) + f" | {s['mcp_loop_pass_pct']}% |")
    lines.append("\nFull machine-readable per-task trajectories: `C:\\Users\\Arsen\\Desktop\\prism_outsource_sandbox\\bench\\mcp_arena_40_results.json`\n")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="PrismBench v1.0 MCP Arena runner")
    ap.add_argument("--tasks", default=str(DEFAULT_TASKS))
    ap.add_argument("--limit", type=int, default=40)
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--models", default="positionapi/gpt-6.3-astra#high,positionapi/claude-fable-5.2#high")
    ap.add_argument("--base-url", default="https://positionapi.top/v1")
    ap.add_argument("--api-key", default="")
    ap.add_argument("--env-file", default=str(REPO / "training" / "cloud" / ".env"))
    ap.add_argument("--config", default=str(DEFAULT_CONFIG))
    ap.add_argument("--top-p", type=float, default=None)
    ap.add_argument("--top-k", type=int, default=None)
    ap.add_argument("--disable-thinking", action="store_true")
    ap.add_argument("--prism-bin", default=str(DEFAULT_PRISM))
    ap.add_argument("--prism-mcp", default=str(DEFAULT_PRISM_MCP))
    ap.add_argument("--stdlib", default=str(SANDBOX_ROOT / "stdlib"))
    ap.add_argument("--rustc", default=shutil.which("rustc") or "rustc")
    ap.add_argument("--max-steps", type=int, default=4)
    ap.add_argument("--max-tokens", type=int, default=3000)
    ap.add_argument("--temperature", type=float, default=0.0)
    ap.add_argument("--tool-timeout", type=float, default=120.0)
    ap.add_argument("--model-timeout", type=int, default=180)
    ap.add_argument("--tool-output-chars", type=int, default=3500)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--out", default=str(DEFAULT_OUT_JSON))
    ap.add_argument("--markdown-out", default=str(DEFAULT_OUT_MD))
    args = ap.parse_args(argv)
    api_key = args.api_key.strip() or read_dotenv_key(Path(args.env_file)) or read_positionapi_key(Path(args.config))
    if not api_key:
        print("ERROR: API key not found (--api-key, --env-file, env POSITIONAPI_API_KEY, or ~/.config/opencode/opencode.jsonc)", file=sys.stderr)
        return 2
    prism = Path(args.prism_bin)
    prism_mcp = Path(args.prism_mcp)
    stdlib_src = Path(args.stdlib)
    for p in (prism, prism_mcp, stdlib_src):
        if not p.exists():
            print(f"ERROR: missing {p}", file=sys.stderr)
            return 2
    tasks = load_tasks(Path(args.tasks))
    selected = select_tasks(tasks, args.limit, args.seed)
    model_specs = [m.strip() for m in args.models.split(",") if m.strip()]
    # compute compact diagnostic for repair tasks locally once (never includes hidden tests)
    diags: dict[str, str] = {}
    tmp_diag = Path(tempfile.mkdtemp(prefix="mcp_arena_diag_"))
    for t in selected:
        if t.get("category") == "repair_1step":
            task_diag_dir = tmp_diag / t["id"]
            task_diag_dir.mkdir(parents=True, exist_ok=True)
            diags[t["id"]] = compact_broken_diag(t, prism, stdlib_src, task_diag_dir)
    shutil.rmtree(tmp_diag, ignore_errors=True)
    jobs = [(t, spec) for spec in model_specs for t in selected]
    print(f"START MCP Arena: {len(selected)} tasks x {len(model_specs)} models = {len(jobs)} runs, workers={args.workers}, seed={args.seed}", flush=True)
    results: dict[str, dict[str, Any]] = {spec: {} for spec in model_specs}
    started = time.time()
    done = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = {pool.submit(solve_one, t, spec, args, api_key, prism, prism_mcp, stdlib_src, diags.get(t["id"], "")): (t, spec) for t, spec in jobs}
        for fut in concurrent.futures.as_completed(futures):
            t, spec = futures[fut]
            try:
                _, rec = fut.result()
            except Exception as exc:  # noqa: BLE001
                rec = {"id": t["id"], "category": t["category"], "profile": t["profile"], "model_spec": spec,
                       "errors": [f"worker: {type(exc).__name__}: {exc}"], "steps": [], "mcp_calls": 0,
                       "latency_sec": 0.0, "mcp_latency_sec": 0.0, "model_latency_sec": 0.0, "judge_sec": 0.0,
                       "prompt_tokens": 0, "completion_tokens": 0,
                       "tokens_total": 0, "first_turn_clean_pass": False, "mcp_loop_pass": False}
            results.setdefault(spec, {})[t["id"]] = rec
            done += 1
            if done % 10 == 0 or done == len(jobs):
                print(f"PROGRESS {done}/{len(jobs)} elapsed={time.time()-started:.0f}s", flush=True)
    doc: dict[str, Any] = {
        "benchmark": "PrismBench v1.0 MCP Arena",
        "created_utc": utcnow(),
        "seed": args.seed,
        "limit": args.limit,
        "max_steps": args.max_steps,
        "temperature": args.temperature,
        "top_p": args.top_p,
        "top_k": args.top_k,
        "disable_thinking": bool(args.disable_thinking),
        "base_url": args.base_url,
        "task_ids": [t["id"] for t in selected],
        "task_categories": {t["id"]: t["category"] for t in selected},
        "tasks_sha256": hashlib.sha256(Path(args.tasks).read_bytes()).hexdigest(),
        "task_data_note": "v1.0.0 strict example validation rejects duplicate examples; 31 hidden-example sets (30 v10 ex_* + pb1-comp-07 bump) were made distinct and all 120 references re-verified before this run.",
        "prism_mcp_version": "1.0.0",
        "prism_mcp_sha256": sha256_file(prism_mcp),
        "prism_exe_sha256": sha256_file(prism),
        "models": {},
        "single_shot_baselines": single_shot_table(),
    }
    for spec in model_specs:
        recs = [results[spec][t["id"]] for t in selected]
        provider = "positionapi" if "positionapi" in args.base_url else ("local-llama" if ("127.0.0.1" in args.base_url or "localhost" in args.base_url) else "openai-compatible")
        doc["models"][spec] = {
            "provider": provider,
            "model": parse_model_spec(spec)[0],
            "variant": parse_model_spec(spec)[1],
            "summary": summarize_model(recs),
            "tasks": {r["id"]: r for r in recs},
        }
    doc["summary"] = {
        "total_tasks": len(selected),
        "models": model_specs,
        "runs": len(jobs),
        "elapsed_sec": round(time.time() - started, 1),
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    write_markdown(doc, Path(args.markdown_out))
    print("DONE", json.dumps({spec: {k: v for k, v in doc["models"][spec]["summary"].items() if k != "per_category"} for spec in model_specs}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
