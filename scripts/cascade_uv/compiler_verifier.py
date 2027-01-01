"""Prism-IR v1.0.0 compiler pipeline runner (check -> build -> rustc --test)."""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any


def find_rustc() -> str | None:
    found = shutil.which("rustc")
    if found:
        return found
    for cand in (
        Path.home() / ".cargo" / "bin" / ("rustc.exe" if os.name == "nt" else "rustc"),
        Path("/usr/local/bin/rustc"),
    ):
        if cand.is_file():
            return str(cand)
    return None


def _run(cmd: list[str], cwd: Path, timeout: int) -> tuple[int, str]:
    try:
        cp = subprocess.run(
            cmd, cwd=str(cwd), capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=timeout,
        )
        return cp.returncode, (cp.stdout or cp.stderr or "").strip()
    except Exception as exc:  # noqa: BLE001
        return 124, f"{type(exc).__name__}: {exc}"


def _error_codes(output: str) -> list[str]:
    try:
        data = json.loads(output)
        return [str(e.get("code")) for e in data.get("errors", []) if isinstance(e, dict)]
    except Exception:  # noqa: BLE001
        return []


def run_prism_pipeline(
    code: str,
    profile: str,
    prism_bin: str | Path,
    lib_dir: str | Path,
    rustc: str | None = None,
    work_root: str | Path | None = None,
    run_tests: bool = True,
) -> dict[str, Any]:
    if profile not in ("sw-gb", "v10"):
        raise ValueError(f"unsupported profile {profile!r}")
    prism = Path(prism_bin).expanduser().resolve()
    stdlib = Path(lib_dir).expanduser().resolve()
    rustc_path = rustc or find_rustc()
    result: dict[str, Any] = {
        "check": False, "build": False, "rustc_test": False, "tests_run": False,
        "error_codes": [], "error": "",
    }
    if not prism.is_file():
        result["error"] = f"prism binary not found: {prism}"
        return result
    if not stdlib.is_dir():
        result["error"] = f"stdlib dir not found: {stdlib}"
        return result
    if not rustc_path:
        result["error"] = "rustc not found"
        return result
    owned = work_root is None
    base = Path(tempfile.mkdtemp(prefix="prism_reward_")) if owned else Path(work_root)
    base.mkdir(parents=True, exist_ok=True)
    try:
        src = base / "candidate.prism"
        src.write_text(code, encoding="utf-8", newline="\n")
        rc, out = _run(
            [str(prism), "check", str(src), "--profile", profile, "--lib-dir", str(stdlib), "--diag-mode", "compact"],
            base, 20,
        )
        if rc != 0:
            result["error_codes"] = _error_codes(out)
            result["error"] = "prism check failed"
            return result
        result["check"] = True
        gen = base / "candidate.rs"
        target = "rust-nostd" if profile == "sw-gb" else "rust"
        rc, out = _run(
            [str(prism), "build", str(src), "--profile", profile, "--target", target,
             "--lib-dir", str(stdlib), "--diag-mode", "compact", "-o", str(gen)],
            base, 30,
        )
        if rc != 0:
            result["error_codes"] = _error_codes(out)
            result["error"] = "prism build failed"
            return result
        result["build"] = True
        exe = base / ("candidate_tests.exe" if os.name == "nt" else "candidate_tests")
        rc, out = _run([rustc_path, "--edition", "2021", "--test", "-D", "warnings", str(gen), "-o", str(exe)], base, 60)
        if rc != 0:
            result["error_codes"] = _error_codes(out) or [out[-200:]]
            result["error"] = "rustc --test failed"
            return result
        result["rustc_test"] = True
        if run_tests:
            rc, out = _run([str(exe), "--test-threads=1"], base, 30)
            if rc != 0:
                result["error_codes"] = [out[-200:]]
                result["error"] = "generated tests failed"
                return result
            result["tests_run"] = True
        return result
    finally:
        if owned:
            shutil.rmtree(base, ignore_errors=True)


