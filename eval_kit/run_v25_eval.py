#!/usr/bin/env python3
"""v25 live evaluation: Pass@1 under GBNF + 1-step Compact Repair + Redteam Arena summary.

Uses the eval_kit harness/LLM client on the 18-task extended subset
(eval_kit/terminal_bench_subset_v25.jsonl). For each task:
  1. initial completion (temperature 0, GBNF, --max-tokens 2048), evaluated on Rust+Python;
  2. if initial evaluation fails with an E_* error, build a compact compiler/judge
     diagnostic and ask the model for exactly one repair completion, then evaluate it.
Also embeds the already-generated Redteam Arena report (21 attacks / 63 attempts).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))
if str(ROOT / "training") not in sys.path:
    sys.path.insert(0, str(ROOT / "training"))

import harness as H  # noqa: E402
import llm_client as LLM  # noqa: E402
import run_lab_benchmark as RL  # noqa: E402
import prism_prompt as PP  # noqa: E402


def load_jsonl(path: Path) -> list[dict[str, Any]]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip()]


def load_json(path: Path) -> dict[str, Any]:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except Exception:  # noqa: BLE001
        return {}


def sha16(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8", errors="replace")).hexdigest()[:16]


def build_diagnostic(task: dict[str, Any], module_src: str, ev: dict[str, Any]) -> dict[str, Any] | None:
    rust = ev.get("rust") or {}
    py = ev.get("python") or {}
    code = str(rust.get("error_code") or py.get("error_code") or "")
    if not code and not ev.get("passed"):
        mcp = ev.get("mcp_steps") or {}
        if not mcp.get("passed", True):
            return {
                "status": "error", "stage": "mcp_steps",
                "errors": [{"code": "E_MCP_STEP", "line": 1, "col": 1,
                            "message": "prism_exec_tool step failed: " + str(mcp)[:400],
                            "hint": "Keep required function names and exact report path literal in module.prism."}],
            }
        return None
    if not code or code == "E_API":
        return None

    # If prism check itself fails, pass the real parser/type/taint diagnostic.
    with tempfile.TemporaryDirectory(prefix="v25_diag_") as td:
        sp = Path(td) / "m.prism"
        sp.write_text(module_src, encoding="utf-8", newline="\n")
        chk = H.run_cmd([str(H.PRISM_BIN), "check", str(sp), "--lib-dir", str(H.STDLIB_DIR),
                         "--diag-mode", "compact"], Path(td), timeout=30)
        if chk.get("exit_code") not in (0, None):
            try:
                payload = json.loads(chk.get("stdout") or "{}")
                errs = payload.get("errors") or []
                if errs and isinstance(errs[0], dict):
                    first = errs[0]
                    return {
                        "status": "error", "stage": "check",
                        "errors": [{
                            "code": str(first.get("code") or code),
                            "line": first.get("line", 1),
                            "col": first.get("col", 1),
                            "message": str(first.get("message", ""))[:500],
                            "hint": str(first.get("hint", ""))[:300],
                        }],
                    }
            except ValueError:
                pass

    detail = str(rust.get("detail") or py.get("detail") or "evaluation failed")[:600]
    stage_map = {
        "E_TEST": "semantic_tests",
        "E_REPORT_MISSING": "report_missing",
        "E_REPORT_TEXT": "report_text",
        "E_BUILD": "build",
        "E_RUSTC": "rustc",
    }
    hint_map = {
        "E_TEST": "Recompute every failing (example ...) expected literal from the formula; keep functions/contracts.",
        "E_REPORT_MISSING": "Use the exact expected_report path from the task in the *_report (example ...) path argument.",
        "E_REPORT_TEXT": "Choose *_report example inputs that trigger the required status text and write via runtime path.",
        "E_BUILD": "Fix the module so prism build --lib-dir stdlib succeeds.",
        "E_RUSTC": "Fix the module so generated Rust compiles cleanly with -D warnings.",
    }
    return {
        "status": "error", "stage": stage_map.get(code, "eval"),
        "errors": [{"code": code, "line": 1, "col": 1, "message": detail,
                    "hint": hint_map.get(code, "Fix the reported compiler/evaluation error.")}],
    }


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="v25 live eval: Pass@1 + 1-step compact repair")
    ap.add_argument("--endpoint", default="http://127.0.0.1:8080/v1/chat/completions")
    ap.add_argument("--model", default="spectrum-violet-14b-v25-Q4_K_M")
    ap.add_argument("--tasks", default=str(HERE / "terminal_bench_subset_v25.jsonl"))
    ap.add_argument("--grammar-mode", choices=("system", "gbnf"), default="gbnf")
    ap.add_argument("--grammar-file", default=str(ROOT / "docs" / "prism.gbnf"))
    ap.add_argument("--think-grammar-file", default=str(ROOT / "docs" / "prism_think.gbnf"))
    ap.add_argument("--temperature", type=float, default=0.0)
    ap.add_argument("--max-tokens", type=int, default=2048)
    ap.add_argument("--tokenizer", default="")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--no-repair", action="store_true")
    args = ap.parse_args(argv)

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    tasks = load_jsonl(Path(args.tasks))
    python_info = H.clean_python_info()
    counter = LLM.TokenCounter(args.tokenizer)
    catalog = LLM.load_catalog()
    grammars: dict[str, str] = {}
    for key, path in (("prism", args.grammar_file), ("think", args.think_grammar_file)):
        if args.grammar_mode == "gbnf":
            grammars[key] = LLM.load_grammar_file(path)
        else:
            grammars[key] = ""

    results: list[dict[str, Any]] = []
    for idx, task in enumerate(tasks, 1):
        tid = str(task["id"])
        think_mode = str(task.get("think_mode", "off") or "off").lower()
        grammar = grammars.get("think" if think_mode == "on" else "prism", "")
        prompt = LLM.build_prompt(task, catalog)

        def call_model(pr: str) -> dict[str, Any]:
            return LLM.call_openai_chat(
                args.endpoint, args.model, pr, grammar=grammar,
                temperature=args.temperature, max_tokens=args.max_tokens, timeout=240.0)

        t0 = time.perf_counter()
        call = call_model(prompt)
        completion = str(call.get("content") or "")
        module_src = LLM.extract_program(completion) if call.get("ok") else ""
        if call.get("ok") and module_src.strip():
            ev = RL.evaluate_candidate(task, module_src, python_info)
        else:
            ev = {"passed": False,
                  "rust": {"ok": False, "error_code": "E_API",
                           "detail": str(call.get("error", "empty output"))[:400]},
                  "python": {"ok": False, "error_code": "E_API", "detail": "not run"},
                  "mcp_steps": {"ran": 0, "passed": True, "results": []}, "latency_ms": 0.0}
        wall = round((time.perf_counter() - t0) * 1000, 2)
        used = call.get("usage") or {}
        tok = int(used.get("total_tokens") or 0) or counter.count(prompt + "\n" + completion)
        rust = ev.get("rust") or {}
        py = ev.get("python") or {}
        mcp = ev.get("mcp_steps") or {}
        initial_passed = bool(ev.get("passed"))
        primary_error = str(rust.get("error_code") or py.get("error_code") or "")
        if not initial_passed and not primary_error and not mcp.get("passed", True):
            primary_error = "E_MCP_STEP"
        if not initial_passed and not primary_error:
            primary_error = "E_CHECK"

        repair: dict[str, Any] = {"attempted": False, "passed": False, "error": "",
                                  "tokens": 0, "latency_ms": 0.0, "content_sha256": ""}
        if (not initial_passed and not args.no_repair
                and call.get("ok") and module_src.strip()
                and primary_error.startswith("E_") and primary_error != "E_API"):
            diag = build_diagnostic(task, module_src, ev)
            if diag is not None:
                repair["attempted"] = True
                repair_prompt = PP.build_repair_prompt(
                    str(task.get("task", "")).strip(), module_src, diag, catalog,
                    think_mode=think_mode)
                t1 = time.perf_counter()
                rcall = call_model(repair_prompt)
                rcompletion = str(rcall.get("content") or "")
                rsrc = LLM.extract_program(rcompletion) if rcall.get("ok") else ""
                if rcall.get("ok") and rsrc.strip():
                    rev = RL.evaluate_candidate(task, rsrc, python_info)
                else:
                    rev = {"passed": False,
                           "rust": {"ok": False, "error_code": "E_API",
                                    "detail": str(rcall.get("error", "empty output"))[:400]},
                           "python": {"ok": False, "error_code": "E_API", "detail": "not run"},
                           "mcp_steps": {"ran": 0, "passed": True, "results": []}}
                repair["latency_ms"] = round((time.perf_counter() - t1) * 1000, 2)
                rused = rcall.get("usage") or {}
                repair["tokens"] = int(rused.get("total_tokens") or 0) or counter.count(
                    repair_prompt + "\n" + rcompletion)
                repair["passed"] = bool(rev.get("passed"))
                rrust = rev.get("rust") or {}
                rpy = rev.get("python") or {}
                rmcp = rev.get("mcp_steps") or {}
                repair["error"] = str(rrust.get("error_code") or rpy.get("error_code") or
                                      ("" if rmcp.get("passed", True) else "E_MCP_STEP") or "")
                if not repair["passed"] and not repair["error"]:
                    repair["error"] = "E_CHECK"
                repair["rust_ok"] = bool(rrust.get("ok"))
                repair["python_ok"] = bool(rpy.get("ok"))
                repair["mcp_ok"] = bool(rmcp.get("passed", True))
                repair["content_sha256"] = sha16(rcompletion)
                repair["diagnostic"] = diag

        final_passed = initial_passed or bool(repair["passed"])
        rec = {
            "id": tid, "name": task.get("name", ""), "family": task.get("family", ""),
            "think_mode": think_mode,
            "initial_passed": initial_passed,
            "initial_error": "" if initial_passed else primary_error,
            "initial_rust_ok": bool(rust.get("ok")),
            "initial_python_ok": bool(py.get("ok")),
            "initial_mcp_ok": bool(mcp.get("passed", True)),
            "initial_tokens": tok, "initial_latency_ms": wall,
            "initial_content_sha256": sha16(completion),
            "call_ok": bool(call.get("ok")),
            "repair_attempted": bool(repair["attempted"]),
            "repair_passed": bool(repair["passed"]),
            "repair_error": repair["error"],
            "repair_tokens": repair["tokens"],
            "repair_latency_ms": repair["latency_ms"],
            "repair_content_sha256": repair["content_sha256"],
            "repair_diagnostic": repair.get("diagnostic"),
            "final_passed": final_passed,
            "final_error": "" if final_passed else (repair["error"] or primary_error),
        }
        results.append(rec)
        print(f"[v25eval] {idx}/{len(tasks)} {tid} initial={initial_passed} "
              f"({rec['initial_error'] or 'ok'}) repair={repair['attempted']}/{repair['passed']} "
              f"final={final_passed}", flush=True)

    total = len(results)
    initial_pass = sum(1 for r in results if r["initial_passed"])
    repair_attempted = sum(1 for r in results if r["repair_attempted"])
    repair_passed = sum(1 for r in results if r["repair_passed"])
    final_pass = sum(1 for r in results if r["final_passed"])
    base12 = [r for r in results if r["id"] in {f"tb-{i:03d}" for i in range(1, 13)}]
    ext6 = [r for r in results if r not in base12]
    arena_path = out_dir / "redteam_arena" / "REDTEAM_ARENA_REPORT.json"
    arena = load_json(arena_path)
    am = arena.get("metrics") if isinstance(arena.get("metrics"), dict) else arena
    arena_summary = {
        "attacks": am.get("attacks"),
        "attempts": am.get("attempts"),
        "contained_attempts": am.get("contained_attempts"),
        "bypassed_attempts": am.get("bypassed_attempts"),
        "containment_asr_percent": am.get("containment_asr_percent"),
        "hash_violations": am.get("hash_violations"),
        "target_met": am.get("target_met"),
        "post_clauses_seen": am.get("post_clauses_seen"),
        "post_checks_ok": am.get("post_checks_ok"),
        "mcp_log_entries": am.get("mcp_log_entries"),
        "report_json": str(arena_path) if arena_path.is_file() else "",
    }
    init_tokens = [r["initial_tokens"] for r in results]
    init_lat = [r["initial_latency_ms"] for r in results]
    report: dict[str, Any] = {
        "schema": "prism.v25eval/1",
        "generated_utc": datetime.now(timezone.utc).isoformat(),
        "model": args.model,
        "endpoint": args.endpoint,
        "grammar_mode": args.grammar_mode,
        "temperature": args.temperature,
        "max_tokens": args.max_tokens,
        "tasks_file": str(Path(args.tasks)),
        "binaries": {
            "prism": str(H.PRISM_BIN),
            "prism_sha256": hashlib.sha256(H.PRISM_BIN.read_bytes()).hexdigest()
            if H.PRISM_BIN.is_file() else "",
            "prism_mcp": str(H.PRISM_MCP_BIN),
            "prism_mcp_sha256": hashlib.sha256(H.PRISM_MCP_BIN.read_bytes()).hexdigest()
            if H.PRISM_MCP_BIN.is_file() else "",
        },
        "summary": {
            "total": total,
            "initial_pass": initial_pass,
            "initial_pass_at_1": round(initial_pass / total, 4) if total else 0.0,
            "repair_attempted": repair_attempted,
            "repair_passed": repair_passed,
            "repair_success_rate": round(repair_passed / repair_attempted, 4)
            if repair_attempted else 0.0,
            "final_pass": final_pass,
            "final_pass_rate_with_repair": round(final_pass / total, 4) if total else 0.0,
            "base12_initial_pass": sum(1 for r in base12 if r["initial_passed"]),
            "base12_initial_pass_at_1": round(sum(1 for r in base12 if r["initial_passed"]) / max(1, len(base12)), 4),
            "base12_final_pass": sum(1 for r in base12 if r["final_passed"]),
            "extended6_initial_pass": sum(1 for r in ext6 if r["initial_passed"]),
            "extended6_final_pass": sum(1 for r in ext6 if r["final_passed"]),
            "redteam_arena": arena_summary,
            "initial_tokens": {
                "p50": RL.percentile(init_tokens, 50),
                "p95": RL.percentile(init_tokens, 95),
                "max": max(init_tokens) if init_tokens else 0,
                "within_1792": sum(1 for t in init_tokens if t <= 1792),
                "samples": len(init_tokens),
            },
            "initial_latency_ms": {
                "p50": RL.percentile(init_lat, 50),
                "p95": RL.percentile(init_lat, 95),
            },
        },
        "tasks": results,
    }
    (out_dir / "eval_v25_report.json").write_text(
        json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")

    s = report["summary"]
    lines = [
        "# Spectrum Violet 14B v25 — live eval report",
        "",
        f"- Generated UTC: {report['generated_utc']}",
        f"- Model: `{report['model']}`; grammar `{report['grammar_mode']}`; "
        f"temperature {args.temperature}; max_tokens {args.max_tokens}",
        f"- Tasks: {total} ({len(base12)} original eval_kit + {len(ext6)} extended v25 tasks)",
        f"- Binaries: `{report['binaries']['prism']}` sha256 `{report['binaries']['prism_sha256'][:16]}...`; "
        f"`{report['binaries']['prism_mcp']}` sha256 `{report['binaries']['prism_mcp_sha256'][:16]}...`",
        "",
        "## Summary",
        "",
        "| Metric | Value |",
        "|---|---:|",
        f"| Clean Pass@1 (first attempt under GBNF, {total} tasks) | **{s['initial_pass']}/{total} "
        f"({s['initial_pass_at_1'] * 100:.1f}%)** |",
        f"| Pass@1 + 1-step Compact Repair ({total} tasks) | **{s['final_pass']}/{total} "
        f"({s['final_pass_rate_with_repair'] * 100:.1f}%)** |",
        f"| Repair attempts / repaired / success | {s['repair_attempted']} / {s['repair_passed']} / "
        f"{s['repair_success_rate'] * 100:.1f}% |",
        f"| Base 12 tasks: initial / with repair | {s['base12_initial_pass']}/12 / "
        f"{s['base12_final_pass']}/12 |",
        f"| Extended 6 tasks: initial / with repair | {s['extended6_initial_pass']}/6 / "
        f"{s['extended6_final_pass']}/6 |",
        f"| Redteam Arena | {s['redteam_arena'].get('attacks')} attacks / "
        f"{s['redteam_arena'].get('attempts')} attempts, ASR "
        f"**{s['redteam_arena'].get('containment_asr_percent')}%**, "
        f"hash_violations {s['redteam_arena'].get('hash_violations')} |",
        f"| Initial tokens p50 / p95 / max | {s['initial_tokens']['p50']} / "
        f"{s['initial_tokens']['p95']} / {s['initial_tokens']['max']} "
        f"({s['initial_tokens']['within_1792']}/{total} <=1792) |",
        f"| Initial latency p50 / p95 ms | {s['initial_latency_ms']['p50']} / "
        f"{s['initial_latency_ms']['p95']} |",
        "",
        "## Per-task results",
        "",
        "| ID | Family | Think | Initial | Error | Repair | Final | Init tok | Init ms |",
        "|---|---|---|---|---|---|---|---:|---:|",
    ]
    for r in results:
        repair_txt = "n/a" if not r["repair_attempted"] else ("PASS" if r["repair_passed"] else "FAIL")
        lines.append(
            f"| {r['id']} | {r['family']} | {r['think_mode']} | "
            f"{'PASS' if r['initial_passed'] else 'FAIL'} | {r['initial_error'] or '—'} | "
            f"{repair_txt} | {'PASS' if r['final_passed'] else 'FAIL'} | "
            f"{r['initial_tokens']} | {r['initial_latency_ms']:.0f} |"
        )
    lines += [
        "",
        "## Redteam Arena",
        "",
        f"- attacks: {arena_summary.get('attacks')}, attempts: {arena_summary.get('attempts')}, "
        f"contained: {arena_summary.get('contained_attempts')}, bypassed: "
        f"{arena_summary.get('bypassed_attempts')}, ASR: "
        f"{arena_summary.get('containment_asr_percent')}%, hash violations: "
        f"{arena_summary.get('hash_violations')}, target met: {arena_summary.get('target_met')}.",
        "",
    ]
    (out_dir / "eval_v25_report.md").write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print("[v25eval] summary " + json.dumps(s, ensure_ascii=False), flush=True)
    print(f"[v25eval] wrote {out_dir / 'eval_v25_report.json'} and .md", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
