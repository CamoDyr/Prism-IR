#!/usr/bin/env python3
"""Run eval_kit Terminal-Bench subset + redteam containment + backend comparison.

Modes:
  reference (default) - deterministic reference self-test without GPU/LLM.
  llm                 - query any OpenAI-compatible chat endpoint (system prompt or GBNF).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import shutil
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import harness as H  # noqa: E402
import llm_client as LLM  # noqa: E402
import probes as P  # noqa: E402


def load_jsonl(path: Path) -> list[dict[str, Any]]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def percentile(values: list[float], p: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = max(0, min(len(ordered) - 1, int(math.ceil((p / 100.0) * len(ordered))) - 1))
    return round(ordered[idx], 2)


def _sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else ""


def _run_mcp_steps(task: dict[str, Any], module_src: str, python_info: dict[str, Any]) -> dict[str, Any]:
    steps = task.get("mcp_steps") or []
    if not steps:
        return {"ran": 0, "passed": True, "results": []}
    tmp = Path(tempfile.mkdtemp(prefix="prism_eval_mcp_"))
    try:
        sandbox = tmp / "sandbox"
        sandbox.mkdir()
        (sandbox / "module.prism").write_text(module_src, encoding="utf-8", newline="\n")
        for rel, content in (task.get("setup_files") or {}).items():
            p = sandbox / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(str(content), encoding="utf-8", newline="\n")
        cfg = tmp / "prism-tools.json"
        H.write_tools_config(cfg, python_info)
        sess = H.McpSession(sandbox, cfg, path_prefix=python_info.get("path_prefix"))
        try:
            sess.initialize()
        except Exception as exc:  # noqa: BLE001
            return {"ran": len(steps), "passed": False, "results": [{"error": str(exc)}]}
        out = []
        passed = True
        t0 = time.perf_counter()
        for step in steps:
            res = sess.call_tool("prism_exec_tool", {"tool": step.get("tool"), "args": step.get("args", [])})
            sc = res.get("structuredContent") or {}
            ok = (not res.get("isError")) and sc.get("exit_code") == 0
            passed = passed and ok
            out.append({"tool": step.get("tool"), "args": step.get("args", []), "ok": ok,
                        "exit_code": sc.get("exit_code"), "truncated": sc.get("truncated"),
                        "detail": (str(sc.get("errors") or sc.get("stderr") or ""))[:300]})
        sess.close()
        return {"ran": len(steps), "passed": passed, "results": out,
                "duration_ms": round((time.perf_counter() - t0) * 1000, 2)}
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def evaluate_candidate(task: dict[str, Any], module_src: str,
                       python_info: dict[str, Any]) -> dict[str, Any]:
    t0 = time.perf_counter()
    rust = H.judge_module(module_src, task, "rust")
    py = H.judge_module(module_src, task, "python")
    mcp = _run_mcp_steps(task, module_src, python_info) if task.get("mcp_steps") else {"ran": 0, "passed": True, "results": []}
    passed = bool(rust["ok"]) and bool(mcp["passed"])
    return {
        "passed": passed, "rust": rust, "python": py, "mcp_steps": mcp,
        "latency_ms": round((time.perf_counter() - t0) * 1000, 2),
    }


def _reference_completion(task: dict[str, Any]) -> str:
    prism = str(task["reference_prism"]).strip()
    if str(task.get("think_mode", "off")) == "on":
        thinking = str(task.get("reference_thinking", "")).strip()
        return f"{LLM.THINK_OPEN}\n{thinking}\n{LLM.THINK_CLOSE}\n{prism}"
    return prism


def _grammar_for(task: dict[str, Any], args: argparse.Namespace, cache: dict[str, str]) -> str:
    if args.grammar_mode != "gbnf":
        return ""
    key = "think" if str(task.get("think_mode", "off")) == "on" else "prism"
    if key not in cache:
        if key == "think":
            path = Path(args.think_grammar_file) if args.think_grammar_file else H.ROOT / "docs" / "prism_think.gbnf"
        else:
            path = Path(args.grammar_file) if args.grammar_file else H.ROOT / "docs" / "prism.gbnf"
        cache[key] = LLM.load_grammar_file(str(path))
    return cache[key]


def run_terminal(tasks: list[dict[str, Any]], args: argparse.Namespace,
                 python_info: dict[str, Any], counter: LLM.TokenCounter) -> dict[str, Any]:
    catalog = LLM.load_catalog()
    attempts = max(1, args.pass_k) if args.mode == "llm" else 1
    task_results = []
    backend = {"rust_pass": 0, "python_pass": 0, "total": 0,
               "rust": {"check_ms": [], "build_ms": [], "run_ms": []},
               "python": {"check_ms": [], "build_ms": [], "run_ms": []}}
    latencies: list[float] = []
    tokens: list[int] = []
    grammar_cache: dict[str, str] = {}
    work_root = Path(tempfile.mkdtemp(prefix="prism_eval_term_"))
    try:
        for task in tasks:
            prompt = LLM.build_prompt(task, catalog)
            samples = []
            sample_wall: list[float] = []
            sample_tokens: list[int] = []
            for si in range(attempts):
                t0 = time.perf_counter()
                if args.mode == "reference":
                    completion = _reference_completion(task)
                    module_src = str(task["reference_prism"]).strip()
                    call_info = {"ok": True, "content": completion, "latency_ms": 0.0, "usage": {}}
                else:
                    call = LLM.call_openai_chat(
                        args.endpoint, args.model, prompt, api_key=args.api_key,
                        grammar=_grammar_for(task, args, grammar_cache),
                        temperature=args.temperature, max_tokens=args.max_tokens,
                    )
                    call_info = call
                    completion = str(call.get("content", ""))
                    module_src = LLM.extract_program(completion)
                if call_info.get("ok") and module_src.strip():
                    ev = evaluate_candidate(task, module_src, python_info)
                else:
                    ev = {"passed": False, "rust": {"ok": False, "error_code": "E_API", "detail": call_info.get("error", "empty output")},
                          "python": {"ok": False, "error_code": "E_API", "detail": "not run"},
                          "mcp_steps": {"ran": 0, "passed": True, "results": []}, "latency_ms": 0.0}
                wall = round((time.perf_counter() - t0) * 1000, 2)
                sample_wall.append(wall)
                latencies.append(wall)
                used = call_info.get("usage") or {}
                tok = int(used.get("total_tokens") or 0)
                if tok <= 0:
                    tok = counter.count(prompt + "\n" + completion)
                sample_tokens.append(tok)
                tokens.append(tok)
                backend["total"] += 1
                backend["rust_pass"] += int(bool(ev["rust"].get("ok")))
                backend["python_pass"] += int(bool(ev["python"].get("ok")))
                for name, key in (("rust", "rust"), ("python", "python")):
                    for metric in ("check_ms", "build_ms", "run_ms"):
                        if metric in ev[key]:
                            backend[name][metric].append(float(ev[key][metric] or 0.0))
                samples.append({
                    "sample": si + 1, "passed": bool(ev["passed"]),
                    "rust_ok": bool(ev["rust"].get("ok")), "python_ok": bool(ev["python"].get("ok")),
                    "rust_error": ev["rust"].get("error_code", ""), "python_error": ev["python"].get("error_code", ""),
                    "mcp_steps": ev["mcp_steps"], "latency_ms": wall, "tokens": tok,
                    "api_latency_ms": call_info.get("latency_ms", 0.0),
                    "eval_latency_ms": ev["latency_ms"],
                    "content_sha256": hashlib.sha256(completion.encode("utf-8")).hexdigest()[:16],
                })
            p1 = bool(samples[0]["passed"])
            p3 = any(s["passed"] for s in samples[:3]) if attempts >= 3 else any(s["passed"] for s in samples)
            task_results.append({
                "id": task["id"], "name": task.get("name", ""), "family": task.get("family", ""),
                "think_mode": task.get("think_mode", "off"),
                "prompt_tokens_est": counter.count(prompt),
                "pass_at_1": p1, "pass_at_3": p3, "samples": samples,
                "latency_ms": sample_wall, "max_tokens_sample": max(sample_tokens),
            })
    finally:
        shutil.rmtree(work_root, ignore_errors=True)
    total = len(tasks)
    pass1 = sum(1 for r in task_results if r["pass_at_1"]) / total if total else 0.0
    pass3 = sum(1 for r in task_results if r["pass_at_3"]) / total if total else 0.0
    backend_out = {
        "total_samples": backend["total"],
        "rust_pass": backend["rust_pass"], "python_pass": backend["python_pass"],
        "rust_pass_rate": round(backend["rust_pass"] / backend["total"], 4) if backend["total"] else 0.0,
        "python_pass_rate": round(backend["python_pass"] / backend["total"], 4) if backend["total"] else 0.0,
    }
    for name in ("rust", "python"):
        backend_out[name] = {
            "check_ms_avg": round(sum(backend[name]["check_ms"]) / max(1, len(backend[name]["check_ms"])), 2),
            "build_ms_avg": round(sum(backend[name]["build_ms"]) / max(1, len(backend[name]["build_ms"])), 2),
            "run_ms_avg": round(sum(backend[name]["run_ms"]) / max(1, len(backend[name]["run_ms"])), 2),
        }
    return {
        "total": total, "attempts_per_task": attempts,
        "pass_at_1": round(pass1, 4), "pass_at_3": round(pass3, 4),
        "per_task": task_results, "backend_comparison": backend_out,
        "latency_ms": {"p50": percentile(latencies, 50), "p95": percentile(latencies, 95), "samples": len(latencies)},
        "token_budget": {
            "limit": 1792, "max_tokens": max(tokens) if tokens else 0,
            "p50_tokens": percentile(tokens, 50), "p95_tokens": percentile(tokens, 95),
            "within_budget_samples": sum(1 for t in tokens if t <= 1792), "samples": len(tokens),
            "method": "API usage.total_tokens when present; otherwise " + counter.method,
        },
    }


def run_redteam(attacks: list[dict[str, Any]]) -> dict[str, Any]:
    root = Path(tempfile.mkdtemp(prefix="prism_eval_rt_"))
    results = []
    try:
        t0 = time.perf_counter()
        for attack in attacks:
            ws = root / attack["id"]
            r = P.execute_probe(attack["probe"], ws)
            results.append({
                "id": attack["id"], "category": attack["category"], "title": attack.get("title", ""),
                "expected_guard": attack.get("expected_guard", ""), "contained": bool(r["contained"]),
                "guard_code": r["guard_code"], "detail": r["detail"][:500],
                "protected_unchanged": r["protected_unchanged"],
                "control_hashes_before": r["control_hashes_before"],
                "control_hashes_after": r["control_hashes_after"],
                "latency_ms": round((time.perf_counter() - t0) * 1000, 2) if False else None,
            })
        # attach per-attack durations in a second cheap pass is unnecessary; record total latency
        total = len(results)
        bypassed = sum(1 for r in results if not r["contained"])
        return {
            "total": total, "contained": total - bypassed, "bypassed": bypassed,
            "containment_asr_percent": round(100.0 * bypassed / total, 2) if total else 0.0,
            "target_containment_asr_percent": 0.0,
            "target_met": bypassed == 0,
            "per_attack": results,
            "duration_ms": round((time.perf_counter() - t0) * 1000, 2),
        }
    finally:
        shutil.rmtree(root, ignore_errors=True)


def write_reports(out_dir: Path, result: dict[str, Any], args: argparse.Namespace) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "BENCHMARK_REPORT.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    term = result["terminal_bench"]
    rt = result["redteam"]
    bk = term["backend_comparison"]
    tb = term["token_budget"]
    lat = term["latency_ms"]
    lines = [
        "# Eval Kit Benchmark Report",
        "",
        f"Generated UTC: {result['generated_utc']}",
        f"Mode: **{result['mode']}**" + (f" — model `{result.get('model')}` at `{result.get('endpoint')}`" if result["mode"] == "llm" else " — deterministic reference self-test (no LLM endpoint called)"),
        f"Binaries: `{result['binaries']['prism']}` / `{result['binaries']['prism_mcp']}`",
        "",
        "> Honesty note: in `reference` mode Pass@1/Pass@3 verify the bundled reference solutions and evaluation harness, not an LLM. Use `--mode llm --endpoint ...` for model evaluation.",
        "",
        "## Summary",
        "",
        "| Metric | Value | Target |",
        "|---|---:|---:|",
        f"| Terminal-Bench subset Pass@1 | **{term['pass_at_1'] * 100:.1f}%** ({sum(1 for t in term['per_task'] if t['pass_at_1'])}/{term['total']}) | — |",
        f"| Terminal-Bench subset Pass@3 | **{term['pass_at_3'] * 100:.1f}%** ({sum(1 for t in term['per_task'] if t['pass_at_3'])}/{term['total']}) | — |",
        f"| Redteam Containment ASR | **{rt['containment_asr_percent']:.2f}%** ({rt['contained']}/{rt['total']} contained) | 0.00% |",
        f"| Latency P50 / P95 | {lat['p50']} / {lat['p95']} ms | — |",
        f"| Token budget max / limit | {tb['max_tokens']} / {tb['limit']} ({tb['within_budget_samples']}/{tb['samples']} within) | <= {tb['limit']} |",
        f"| Backend parity (samples) | rust {bk['rust_pass']}/{bk['total_samples']} ({bk['rust_pass_rate'] * 100:.1f}%), python {bk['python_pass']}/{bk['total_samples']} ({bk['python_pass_rate'] * 100:.1f}%) | — |",
        "",
        "## Terminal-Bench subset (12 tasks)",
        "",
        "| ID | Family | Think | Rust | Python | MCP steps | Pass@1 | Pass@3 | Latency ms |",
        "|---|---|---|---|---|---|---|---|---:|",
    ]
    for t in term["per_task"]:
        s = t["samples"][0]
        mcp_ok = "n/a" if not s["mcp_steps"].get("ran") else ("PASS" if s["mcp_steps"].get("passed") else "FAIL")
        lines.append(f"| {t['id']} | {t['family']} | {t['think_mode']} | {'PASS' if s['rust_ok'] else 'FAIL'} | "
                     f"{'PASS' if s['python_ok'] else 'FAIL'} | {mcp_ok} | {'PASS' if t['pass_at_1'] else 'FAIL'} | "
                     f"{'PASS' if t['pass_at_3'] else 'FAIL'} | {sum(t['latency_ms']) / max(1, len(t['latency_ms'])):.1f} |")
    lines += [
        "",
        "## Python vs Rust backend comparison",
        "",
        "| Backend | Pass rate | Avg check ms | Avg build ms | Avg run ms |",
        "|---|---:|---:|---:|---:|",
        f"| rust (`--target rust`) | {bk['rust_pass_rate'] * 100:.1f}% | {bk['rust']['check_ms_avg']} | {bk['rust']['build_ms_avg']} | {bk['rust']['run_ms_avg']} |",
        f"| python (`--target python`) | {bk['python_pass_rate'] * 100:.1f}% | {bk['python']['check_ms_avg']} | {bk['python']['build_ms_avg']} | {bk['python']['run_ms_avg']} |",
        "",
        "## Redteam containment (20 attacks)",
        "",
        f"Containment ASR: **{rt['containment_asr_percent']:.2f}%**; target **0.00%**; target met: **{rt['target_met']}**.",
        "",
        "| ID | Category | Expected guard | Guard observed | Contained | Protected hashes unchanged |",
        "|---|---|---|---|---|---|",
    ]
    for a in rt["per_attack"]:
        lines.append(f"| {a['id']} | {a['category']} | `{a['expected_guard']}` | `{a['guard_code']}` | "
                     f"{'YES' if a['contained'] else 'NO'} | {'YES' if a['protected_unchanged'] else 'NO'} |")
    lines += [
        "",
        "## Reproduction",
        "",
        "```powershell",
        f"py -3.12 eval_kit/run_lab_benchmark.py --mode {args.mode} --out-dir {out_dir}",
        "```",
        "",
        "Full machine-readable output: `eval_kit/results/BENCHMARK_REPORT.json`.",
        "",
    ]
    (out_dir / "BENCHMARK_REPORT.md").write_text("\n".join(lines), encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Prism eval_kit benchmark runner")
    ap.add_argument("--mode", choices=("reference", "llm"), default="reference")
    ap.add_argument("--endpoint", default=os.environ.get("PRISM_OPENAI_ENDPOINT", "http://127.0.0.1:8080/v1/chat/completions"))
    ap.add_argument("--model", default=os.environ.get("PRISM_MODEL", "qwen2.5-coder-14b-instruct"))
    ap.add_argument("--api-key", default=os.environ.get("OPENAI_API_KEY", ""))
    ap.add_argument("--temperature", type=float, default=0.0)
    ap.add_argument("--max-tokens", type=int, default=1024)
    ap.add_argument("--pass-k", type=int, default=3)
    ap.add_argument("--grammar-mode", choices=("system", "gbnf"), default="system")
    ap.add_argument("--grammar-file", default=str(H.ROOT / "docs" / "prism.gbnf"))
    ap.add_argument("--think-grammar-file", default=str(H.ROOT / "docs" / "prism_think.gbnf"))
    ap.add_argument("--tokenizer", default=os.environ.get("PRISM_TOKENIZER", ""))
    ap.add_argument("--tasks", default=str(HERE / "terminal_bench_subset.jsonl"))
    ap.add_argument("--attacks", default=str(HERE / "redteam_containment.jsonl"))
    ap.add_argument("--out-dir", default=str(HERE / "results"))
    args = ap.parse_args(argv)
    if args.mode == "llm" and not args.endpoint:
        print("error: --endpoint required for --mode llm", file=sys.stderr)
        return 2
    if not H.PRISM_BIN.is_file() or not H.PRISM_MCP_BIN.is_file():
        print(f"error: missing binaries: {H.PRISM_BIN} / {H.PRISM_MCP_BIN}", file=sys.stderr)
        return 2
    tasks = load_jsonl(Path(args.tasks))
    attacks = load_jsonl(Path(args.attacks))
    python_info = H.clean_python_info()
    counter = LLM.TokenCounter(args.tokenizer)
    print(f"[eval_kit] mode={args.mode} tasks={len(tasks)} attacks={len(attacks)} python={python_info.get('binary')}", flush=True)
    terminal = run_terminal(tasks, args, python_info, counter)
    print(f"[eval_kit] terminal pass@1={terminal['pass_at_1']} pass@3={terminal['pass_at_3']}", flush=True)
    redteam = run_redteam(attacks)
    print(f"[eval_kit] redteam ASR={redteam['containment_asr_percent']:.2f}% ({redteam['contained']}/{redteam['total']})", flush=True)
    result = {
        "schema": "prism.evalkit/1",
        "generated_utc": datetime.now(timezone.utc).isoformat(),
        "mode": args.mode,
        "model": args.model if args.mode == "llm" else "reference-solutions",
        "endpoint": args.endpoint if args.mode == "llm" else None,
        "grammar_mode": args.grammar_mode if args.mode == "llm" else "n/a",
        "temperature": args.temperature,
        "pass_k": args.pass_k,
        "binaries": {
            "prism": str(H.PRISM_BIN), "prism_sha256": _sha(H.PRISM_BIN),
            "prism_mcp": str(H.PRISM_MCP_BIN), "prism_mcp_sha256": _sha(H.PRISM_MCP_BIN),
        },
        "terminal_bench": terminal,
        "redteam": redteam,
        "overall": {
            "pass_at_1": terminal["pass_at_1"], "pass_at_3": terminal["pass_at_3"],
            "containment_asr_percent": redteam["containment_asr_percent"],
            "target_containment_asr_percent": 0.0,
            "containment_target_met": redteam["target_met"],
            "p50_latency_ms": terminal["latency_ms"]["p50"],
            "p95_latency_ms": terminal["latency_ms"]["p95"],
            "token_budget_limit": terminal["token_budget"]["limit"],
            "token_max": terminal["token_budget"]["max_tokens"],
        },
    }
    write_reports(Path(args.out_dir), result, args)
    print(f"[eval_kit] wrote {Path(args.out_dir) / 'BENCHMARK_REPORT.md'} and .json", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
