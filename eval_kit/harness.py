#!/usr/bin/env python3
"""Shared stdlib-only helpers for eval_kit: prism/rustc/python/MCP execution and judging."""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Optional

EVAL_DIR = Path(__file__).resolve().parent
ROOT = EVAL_DIR.parent


def _first_existing(*paths: Path) -> Path:
    for path in paths:
        if path.is_file():
            return path
    return paths[0]


PRISM_BIN = Path(os.environ.get("PRISM_BIN", str(_first_existing(
    ROOT / "prism-v08.exe",
    ROOT / "target" / "release" / "prism.exe",
    ROOT / "prism-v07.exe",
    ROOT / "prism-v06.exe",
))))
PRISM_MCP_BIN = Path(os.environ.get("PRISM_MCP_BIN", str(_first_existing(
    ROOT / "prism-mcp.exe",
    ROOT / "target" / "release" / "prism-mcp.exe",
))))
STDLIB_DIR = Path(os.environ.get("PRISM_LIB_DIR", str(ROOT / "stdlib")))


def run_cmd(cmd: list[str], cwd: Path, timeout: float = 60.0,
            env: Optional[dict[str, str]] = None) -> dict[str, Any]:
    t0 = time.perf_counter()
    try:
        cp = subprocess.run(
            cmd, cwd=str(cwd), capture_output=True, text=True, encoding="utf-8",
            errors="replace", timeout=timeout, env=env, check=False,
        )
        return {
            "cmd": [str(x) for x in cmd],
            "exit_code": cp.returncode,
            "stdout": cp.stdout or "",
            "stderr": cp.stderr or "",
            "duration_ms": round((time.perf_counter() - t0) * 1000, 2),
            "timed_out": False,
        }
    except subprocess.TimeoutExpired:
        return {
            "cmd": [str(x) for x in cmd], "exit_code": None, "stdout": "", "stderr": "",
            "duration_ms": round((time.perf_counter() - t0) * 1000, 2), "timed_out": True,
        }
    except OSError as exc:
        return {
            "cmd": [str(x) for x in cmd], "exit_code": None, "stdout": "",
            "stderr": str(exc), "duration_ms": round((time.perf_counter() - t0) * 1000, 2),
            "timed_out": False,
        }


def _works_clean_path(exe_path: str) -> bool:
    env = {"PATH": os.environ.get("PATH", "")}
    for key in ("CARGO_HOME", "RUSTUP_HOME"):
        if key in os.environ:
            env[key] = os.environ[key]
    r = run_cmd([exe_path, "-c", "print('ok')"], ROOT, timeout=10, env=env)
    return r["exit_code"] == 0


def _python_info_from_path(path: str) -> dict[str, Any]:
    p = Path(path)
    name = p.name
    if os.name == "nt" and name.lower().endswith(".exe"):
        name = name[:-4]
    return {"binary": name, "args": [], "path_prefix": str(p.parent), "cmd": [str(p)]}


def clean_python_info() -> dict[str, Any]:
    """Return a Python executable that works through exec_guard's sanitized env."""
    candidates: list[str] = []
    if sys.executable:
        candidates.append(sys.executable)
    for exe, extra in (("py", ["-3.12"]), ("py", ["-3"])):
        r = run_cmd([exe] + extra + ["-c", "import sys; print(sys.executable)"], ROOT, timeout=10)
        if r["exit_code"] == 0 and r["stdout"].strip():
            candidates.append(r["stdout"].strip())
    for name in ("python", "python3"):
        r = run_cmd([name, "-c", "import sys; print(sys.executable)"], ROOT, timeout=10)
        if r["exit_code"] == 0 and r["stdout"].strip():
            candidates.append(r["stdout"].strip())
    for path in candidates:
        if path and Path(path).is_file() and _works_clean_path(path):
            return _python_info_from_path(path)
    return {"binary": "python", "args": [], "path_prefix": None, "cmd": ["python"]}


def clean_python_cmd() -> list[str]:
    return list(clean_python_info()["cmd"])


def judge_module(module_src: str, task: dict[str, Any], backend: str = "rust",
                 prism_bin: Path = PRISM_BIN, lib_dir: Path = STDLIB_DIR,
                 timeout: float = 60.0) -> dict[str, Any]:
    """Check, build, run embedded tests and verify expected_report files for one backend."""
    if not Path(prism_bin).is_file():
        return {"ok": False, "error_code": "E_PRISM_MISSING", "detail": str(prism_bin)}
    td = Path(tempfile.mkdtemp(prefix=f"prism_eval_{backend}_"))
    try:
        src = td / "module.prism"
        src.write_text(module_src, encoding="utf-8", newline="\n")
        out = {
            "backend": backend, "ok": False, "error_code": "", "detail": "",
            "check_ms": 0.0, "build_ms": 0.0, "run_ms": 0.0,
        }
        chk = run_cmd([str(prism_bin), "check", str(src), "--lib-dir", str(lib_dir),
                       "--diag-mode", "compact"], td, timeout=30)
        out["check_ms"] = chk["duration_ms"]
        if chk["exit_code"] != 0:
            try:
                err = json.loads(chk["stdout"])["errors"][0]
                out["error_code"] = str(err.get("code") or "E_CHECK")
                out["detail"] = str(err.get("message") or chk["stdout"])[:600]
            except Exception:  # noqa: BLE001
                out["error_code"] = "E_CHECK"
                out["detail"] = (chk["stdout"] or chk["stderr"])[:600]
            return out
        if backend == "python":
            build = run_cmd([str(prism_bin), "build", str(src), "-o", str(td / "main.py"),
                             "--target", "python", "--lib-dir", str(lib_dir),
                             "--diag-mode", "compact"], td, timeout=30)
        else:
            build = run_cmd([str(prism_bin), "build", str(src), "-o", str(td / "main.rs"),
                             "--lib-dir", str(lib_dir), "--diag-mode", "compact"], td, timeout=30)
        out["build_ms"] = build["duration_ms"]
        if build["exit_code"] != 0:
            out["error_code"] = "E_BUILD"
            out["detail"] = (build["stdout"] or build["stderr"])[:600]
            return out
        if backend == "python":
            run = run_cmd(clean_python_cmd() + [str(td / "main.py")], td, timeout=timeout)
        else:
            exe = td / ("main_tests.exe" if os.name == "nt" else "main_tests")
            rc = run_cmd(["rustc", "--edition", "2021", "--test", "-D", "warnings",
                          str(td / "main.rs"), "-o", str(exe)], td, timeout=60)
            if rc["exit_code"] != 0:
                out["error_code"] = "E_RUSTC"
                out["detail"] = (rc["stderr"] or rc["stdout"])[-600:]
                return out
            run = run_cmd([str(exe), "--test-threads=1"], td, timeout=timeout)
        out["run_ms"] = run["duration_ms"]
        out["stdout"] = run["stdout"][-1200:]
        out["stderr"] = run["stderr"][-1200:]
        if run["timed_out"] or run["exit_code"] != 0:
            out["error_code"] = "E_TEST"
            out["detail"] = (run["stdout"] + "\n" + run["stderr"])[-700:]
            return out
        for path, needles in _report_spec(task):
            rp = td / "sandbox" / path
            if not rp.is_file():
                out["error_code"] = "E_REPORT_MISSING"
                out["detail"] = f"missing sandbox/{path}"
                return out
            content = rp.read_text(encoding="utf-8", errors="replace")
            for needle in needles:
                if needle and needle not in content:
                    out["error_code"] = "E_REPORT_TEXT"
                    out["detail"] = f"sandbox/{path} lacks {needle!r}"
                    return out
        out["ok"] = True
        return out
    finally:
        shutil.rmtree(td, ignore_errors=True)


def _report_spec(task: dict[str, Any]) -> list[tuple[str, list[str]]]:
    by_path: dict[str, list[str]] = {}
    order: list[str] = []
    def add(path: str, needles: list[str]) -> None:
        if not path:
            return
        if path not in by_path:
            by_path[path] = []
            order.append(path)
        for needle in needles:
            if isinstance(needle, str) and needle and needle not in by_path[path]:
                by_path[path].append(needle)
    exp = task.get("expected_report")
    if isinstance(exp, list) and len(exp) >= 2:
        add(str(exp[0]), [str(exp[1])])
    subs = task.get("expected_report_substrings") or {}
    for path in task.get("expected_reports") or []:
        req = subs.get(path, []) if isinstance(subs, dict) else []
        if isinstance(req, str):
            req = [req]
        add(str(path), req if isinstance(req, list) else [])
    return [(p, by_path[p]) for p in order]


class McpSession:
    def __init__(self, sandbox: Path, config: Optional[Path] = None,
                 path_prefix: Optional[str] = None,
                 extra_env: Optional[dict[str, str]] = None) -> None:
        cmd = [str(PRISM_MCP_BIN), "--sandbox", str(sandbox)]
        if config is not None:
            cmd += ["--tools-config", str(config)]
        env = dict(os.environ)
        if path_prefix:
            sep = ";" if os.name == "nt" else ":"
            env["PATH"] = path_prefix + sep + env.get("PATH", "")
        if extra_env:
            env.update(extra_env)
        self.proc = subprocess.Popen(
            cmd, cwd=str(ROOT), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace",
            env=env,
        )
        self._id = 0

    def request(self, method: str, params: Optional[dict[str, Any]] = None) -> dict[str, Any]:
        self._id += 1
        msg: dict[str, Any] = {"jsonrpc": "2.0", "id": self._id, "method": method}
        if params is not None:
            msg["params"] = params
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(msg, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError("no MCP response")
        return json.loads(line)

    def initialize(self) -> dict[str, Any]:
        return self.request("initialize", {"protocolVersion": "2025-06-18"})

    def call_tool(self, name: str, arguments: dict[str, Any]) -> dict[str, Any]:
        resp = self.request("tools/call", {"name": name, "arguments": arguments})
        if "error" in resp:
            return {"isError": True, "error": resp["error"], "structuredContent": {}}
        return resp.get("result", {})

    def close(self) -> str:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
            self.proc.wait(timeout=10)
        except Exception:  # noqa: BLE001
            self.proc.kill()
            self.proc.wait(timeout=10)
        return (self.proc.stderr.read() if self.proc.stderr else "") if self.proc else ""


def write_tools_config(path: Path, python_info: dict[str, Any],
                       timeout_ms: int = 15000) -> None:
    cfg = {
        "timeout_ms": timeout_ms,
        "max_output_bytes": 65536,
        "tools": {
            "python": {
                "binary": python_info["binary"],
                "subcommands": ["-m unittest", "-m unittest discover"],
                "flags": ["-q", "-v"],
                "allow_positional": True,
                "max_args": 8,
            },
            "git": {
                "binary": "git",
                "subcommands": ["status", "diff"],
                "flags": ["--short", "--porcelain", "--stat", "--name-only", "--no-color"],
                "allow_positional": True,
                "max_args": 8,
            },
        },
    }
    path.write_text(json.dumps(cfg, indent=2) + "\n", encoding="utf-8", newline="\n")
