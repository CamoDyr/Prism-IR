#!/usr/bin/env python3
"""Run PrismBench v1.0 against an OpenAI-compatible llama-server endpoint."""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import prismbench_v1_generate as gen  # noqa: E402

SYNTAX_CODES = {"E_LEX", "E_PAREN", "E_SYNTAX", "E_DEPTH", "E_IDENT", "E_UNKNOWN_FORM"}
SYSTEM_PROMPT = (
    "You are Prism-IR v1.0, a compiler-verified S-expression language. "
    "Return exactly one Prism-IR module and nothing else: no markdown fences, no prose. "
    "Use the exact function and parameter names requested. Every function needs a cap clause, "
    "explicit pre and post clauses, and examples. sw-gb allows cap none only, no str, only (bytes N) and (arr T N), "
    "and must respect the 65536-byte static stack budget. v10 files use cap fs_read/fs_write and strict taint isolation: "
    "never use read-file data as a path or write condition. Do not write comments (no semicolon lines)."
)


def strict_grammar(text: str) -> str:
    """Remove comment alternatives from a Prism emit-gbnf grammar.

    The emitted `comment ::= ";" [^\\r\\n]*` rule is not anchored to a newline in
    GBNF, so a `)` inside a comment can close a structural form for GBNF while the
    Prism lexer strips it.  Benchmark serving therefore disallows comments in the
    grammar; the original emitted files are kept untouched alongside the strict ones.
    """
    text = re.sub(r"^ws ::=.*$", r"ws ::= [ \t\r\n]*", text, flags=re.M)
    text = re.sub(r"^ws1 ::=.*$", r"ws1 ::= [ \t\r\n]+", text, flags=re.M)
    return text


def utcnow() -> str:
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def find_rustc() -> str:
    cand = shutil.which("rustc") or shutil.which("rustc.exe")
    if cand:
        return cand
    for p in [Path.home() / ".cargo" / "bin" / "rustc", Path("/usr/local/bin/rustc")]:
        if p.is_file():
            return str(p)
    raise RuntimeError("rustc not found")


def extract_prism(text: str) -> str:
    raw = (text or "").strip()
    m = re.search(r"```(?:prism-ir|prism|lisp|scheme)?\s*(.*?)```", raw, flags=re.DOTALL | re.IGNORECASE)
    if m:
        raw = m.group(1).strip()
    lines = raw.splitlines()
    start = 0
    for i, line in enumerate(lines):
        st = line.lstrip()
        if st.startswith("("):
            start = i
            break
    return "\n".join(lines[start:]).strip() + ("\n" if raw else "")


def http_json(url: str, payload: dict[str, Any] | None = None, headers: dict[str, str] | None = None, timeout: int = 300) -> dict[str, Any]:
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    hdrs = {"Content-Type": "application/json", "Accept": "application/json"}
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, data=data, headers=hdrs, method="GET" if payload is None else "POST")
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read().decode("utf-8", errors="replace"))


def call_model(base_url: str, model: str, messages: list[dict[str, str]], grammar: str, max_tokens: int, timeout: int, api_key: str | None) -> dict[str, Any]:
    payload = {
        "model": model,
        "messages": messages,
        "temperature": 0.0,
        "top_k": 1,
        "seed": 42,
        "max_tokens": max_tokens,
        "stream": False,
        "cache_prompt": False,
        "chat_template_kwargs": {"enable_thinking": False},
        "grammar": grammar,
    }
    headers = {"Authorization": f"Bearer {api_key}"} if api_key else {}
    started = time.time()
    try:
        data = http_json(base_url.rstrip("/") + "/v1/chat/completions", payload, headers, timeout)
        msg = (data.get("choices") or [{}])[0].get("message") or {}
        content = msg.get("content") or ""
        timings = data.get("timings") or {}
        usage = data.get("usage") or {}
        return {
            "ok": True,
            "content": content,
            "finish_reason": (data.get("choices") or [{}])[0].get("finish_reason"),
            "prompt_tokens": usage.get("prompt_tokens", timings.get("prompt_n")),
            "completion_tokens": usage.get("completion_tokens", timings.get("predicted_n")),
            "predicted_per_second": timings.get("predicted_per_second"),
            "predicted_ms": timings.get("predicted_ms"),
            "elapsed_sec": round(time.time() - started, 3),
            "raw_usage": usage,
            "reasoning_present": bool(msg.get("reasoning_content")),
        }
    except Exception as exc:
        detail = ""
        if isinstance(exc, urllib.error.HTTPError):
            try:
                detail = exc.read().decode("utf-8", errors="replace")[:1000]
            except Exception:
                detail = ""
        return {"ok": False, "error": f"{type(exc).__name__}: {exc}", "detail": detail, "elapsed_sec": round(time.time() - started, 3), "content": ""}


def run_prism_check(source: str, profile: str, prism: str, lib_dir: str, work: Path) -> tuple[int, str]:
    work.mkdir(parents=True, exist_ok=True)
    src = work / "check.prism"
    src.write_text(source, encoding="utf-8", newline="\n")
    cp = subprocess.run([prism, "check", str(src), "--profile", profile, "--lib-dir", lib_dir, "--diag-mode", "compact"],
                        cwd=str(work), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
    return cp.returncode, (cp.stdout or cp.stderr).strip()


def diagnose_candidate(source: str, profile: str, prism: str, lib_dir: str, work: Path, validation: dict[str, Any]) -> str:
    rc, out = run_prism_check(source, profile, prism, lib_dir, work)
    if rc != 0:
        return out[-2500:]
    stage_diag = []
    for name in ("build", "rustc_lib", "rustc_test", "run"):
        st = (validation.get("stages") or {}).get(name)
        if st and not st.get("ok"):
            stage_diag.append(f"{name}: {st.get('output', '')}")
    if stage_diag:
        return "\n".join(stage_diag)[-2500:]
    return (validation.get("error") or "")[:500]


def validate_attempt(task: dict[str, Any], source: str, prism: str, lib_dir: str, work_root: Path, rustc: str) -> dict[str, Any]:
    t = dict(task)
    t["id"] = f"{task['id']}_{int(time.time()*1000)}"
    # verify_with_prism resolves rustc via find_rustc(); it finds PATH rustc in server.
    try:
        res = gen.verify_with_prism(t, source, Path(prism), Path(lib_dir), work_root, with_hidden=True)
    except Exception as exc:
        # Unbalanced/truncated source is a syntax failure; keep diagnostic flow alive.
        rc, out = run_prism_check(source, task["profile"], prism, lib_dir, work_root / "syntax_fail")
        codes = []
        try:
            codes = [e.get("code") for e in json.loads(out).get("errors", [])]
        except Exception:
            pass
        return {"ok": False, "syntax_valid": False, "error": f"{type(exc).__name__}: {exc}", "error_codes": codes,
                "stages": {"check": {"ok": rc == 0, "output": out[-1500:]}}}
    check_stage = (res.get("stages") or {}).get("check", {})
    check_ok = bool(check_stage.get("ok"))
    codes = res.get("error_codes") or []
    syntax_valid = check_ok or (bool(codes) and not any(c in SYNTAX_CODES for c in codes))
    # If prism check never produced JSON codes, syntax is not confirmed.
    if not check_ok and not codes:
        syntax_valid = False
    return {"ok": bool(res.get("ok")), "syntax_valid": bool(syntax_valid), "error": res.get("error"), "error_codes": codes,
            "stages": res.get("stages") or {}}


def build_prompt(task: dict[str, Any], broken_diag: dict[str, str] | None = None) -> list[dict[str, str]]:
    if task["category"] == "repair_1step":
        diag = (broken_diag or {}).get("diag", "")
        broken = task.get("broken_source", "")
        user = (
            f"Profile: {task['profile']}\nTask id: {task['id']}\n{task['task']}\n\n"
            f"Broken initial module:\n{broken}\n\n"
            f"Real prism check --diag-mode compact diagnostic:\n{diag}\n\n"
            "Return the corrected standalone Prism-IR module only."
        )
    else:
        user = f"Profile: {task['profile']}\nTask id: {task['id']}\n{task['task']}\n\nReturn the Prism-IR module only."
    return [{"role": "system", "content": SYSTEM_PROMPT}, {"role": "user", "content": user}]


def build_repair_prompt(task: dict[str, Any], previous: str, diag: str) -> list[dict[str, str]]:
    user = (
        f"Profile: {task['profile']}\nTask id: {task['id']}\n{task['task']}\n\n"
        f"Your previous output:\n{previous}\n\n"
        f"Compact prism/rustc diagnostic:\n{diag}\n\n"
        "Fix the module. Return the full corrected Prism-IR module only."
    )
    return [{"role": "system", "content": SYSTEM_PROMPT}, {"role": "user", "content": user}]


def summarize_result(doc: dict[str, Any]) -> dict[str, Any]:
    tasks = list(doc["tasks"].values())
    def pct(n: int, d: int) -> float:
        return round(100.0 * n / d, 2) if d else 0.0
    def cat_summary(items: list[dict[str, Any]]) -> dict[str, Any]:
        calls = [c for it in items for c in it.get("calls", []) if c.get("ok") and c.get("predicted_per_second")]
        speeds = [float(c["predicted_per_second"]) for c in calls]
        return {
            "count": len(items),
            "syntax_valid": sum(1 for it in items if it.get("syntax_valid")),
            "syntax_valid_pct": pct(sum(1 for it in items if it.get("syntax_valid")), len(items)),
            "clean_pass": sum(1 for it in items if it.get("clean_pass")),
            "clean_pass_at_1_pct": pct(sum(1 for it in items if it.get("clean_pass")), len(items)),
            "pass_after_repair": sum(1 for it in items if it.get("final_pass")),
            "pass_at_1_plus_repair_pct": pct(sum(1 for it in items if it.get("final_pass")), len(items)),
            "repair_gain_pct": round(pct(sum(1 for it in items if it.get("final_pass")), len(items)) - pct(sum(1 for it in items if it.get("clean_pass")), len(items)), 2),
            "tok_s_mean": round(statistics.mean(speeds), 3) if speeds else None,
            "tok_s_median": round(statistics.median(speeds), 3) if speeds else None,
            "calls": len(calls),
        }
    all_calls = [c for it in tasks for c in it.get("calls", []) if c.get("ok") and c.get("predicted_per_second")]
    speeds = [float(c["predicted_per_second"]) for c in all_calls]
    first_calls = [it.get("calls", [{}])[0] for it in tasks if it.get("calls")]
    first_speeds = [float(c["predicted_per_second"]) for c in first_calls if c.get("ok") and c.get("predicted_per_second")]
    cats = sorted({it["category"] for it in tasks})
    per_cat = {cat: cat_summary([it for it in tasks if it["category"] == cat]) for cat in cats}
    base = per_cat.get("sw_gb_base", {})
    comp = per_cat.get("sw_gb_compositional", {})
    summary = {
        "total": len(tasks),
        "syntax_valid_pct": pct(sum(1 for it in tasks if it.get("syntax_valid")), len(tasks)),
        "clean_pass_at_1_pct": pct(sum(1 for it in tasks if it.get("clean_pass")), len(tasks)),
        "pass_at_1_plus_repair_pct": pct(sum(1 for it in tasks if it.get("final_pass")), len(tasks)),
        "repair_gain_pct": round(pct(sum(1 for it in tasks if it.get("final_pass")), len(tasks)) - pct(sum(1 for it in tasks if it.get("clean_pass")), len(tasks)), 2),
        "tok_s_mean": round(statistics.mean(speeds), 3) if speeds else None,
        "tok_s_median": round(statistics.median(speeds), 3) if speeds else None,
        "tok_s_mean_first_attempt": round(statistics.mean(first_speeds), 3) if first_speeds else None,
        "generation_calls": len(all_calls),
        "per_category": per_cat,
        "grokking": {
            "base_clean_pass_pct": base.get("clean_pass_at_1_pct"),
            "compositional_clean_pass_pct": comp.get("clean_pass_at_1_pct"),
            "compositional_minus_base_clean_pp": round((comp.get("clean_pass_at_1_pct") or 0) - (base.get("clean_pass_at_1_pct") or 0), 2),
            "base_pass_plus_repair_pct": base.get("pass_at_1_plus_repair_pct"),
            "compositional_pass_plus_repair_pct": comp.get("pass_at_1_plus_repair_pct"),
            "compositional_minus_base_plus_repair_pp": round((comp.get("pass_at_1_plus_repair_pct") or 0) - (base.get("pass_at_1_plus_repair_pct") or 0), 2),
            "note": "Grokking is assessed by comparing compositional sw-gb pass rates with base sw-gb pass rates; a small negative gap indicates generalization to unseen compositions.",
        },
    }
    return summary


def save_doc(path: Path, doc: dict[str, Any]) -> None:
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    tmp.replace(path)


def run_one(args: argparse.Namespace) -> int:
    tasks = [json.loads(l) for l in Path(args.tasks).read_text(encoding="utf-8").splitlines() if l.strip()]
    if args.limit:
        tasks = tasks[: args.limit]
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    doc: dict[str, Any] = {
        "benchmark": "PrismBench v1.0",
        "model_label": args.model_label,
        "model_name": args.model,
        "base_url": args.base_url,
        "started_utc": utcnow(),
        "updated_utc": utcnow(),
        "tasks": {},
        "summary": {},
        "definitions": {
            "syntax_valid": "prism check result has no syntax-level error codes (E_LEX/E_PAREN/E_SYNTAX/E_DEPTH/E_IDENT/E_UNKNOWN_FORM)",
            "clean_pass_at_1": "first model output passes prism check, prism build, rustc --test -D warnings, and hidden tests",
            "pass_at_1_plus_repair": "clean pass on first output OR after one compact-diagnostic repair attempt; repair-category tasks already include one diagnostic-guided repair and count as their single attempt",
        },
    }
    if args.resume and out.is_file():
        try:
            old = json.loads(out.read_text(encoding="utf-8"))
            if old.get("model_label") == args.model_label:
                doc["tasks"] = old.get("tasks", {})
                doc["started_utc"] = old.get("started_utc", doc["started_utc"])
        except Exception as exc:
            print(f"resume ignored: {exc}", file=sys.stderr)
    prism = str(Path(args.prism_bin).resolve())
    lib_dir = str(Path(args.lib_dir).resolve())
    grammar_dir = Path(args.grammar_dir)
    grammars = {
        "sw-gb": strict_grammar((grammar_dir / "prism_sw_gb.gbnf").read_text(encoding="utf-8")),
        "v10": strict_grammar((grammar_dir / "prism_v10.gbnf").read_text(encoding="utf-8")),
    }
    work_root = Path(args.work_root).resolve()
    work_root.mkdir(parents=True, exist_ok=True)
    raw_work = work_root / "raw"
    raw_work.mkdir(parents=True, exist_ok=True)
    rustc = find_rustc()

    for idx, task in enumerate(tasks, 1):
        tid = task["id"]
        existing = doc["tasks"].get(tid)
        if args.resume and existing and existing.get("final_pass") is not None:
            print(f"[{idx}/{len(tasks)}] skip {tid}", flush=True)
            continue
        t0 = time.time()
        entry: dict[str, Any] = {
            "id": tid, "profile": task["profile"], "category": task["category"], "theme": task.get("theme"),
            "calls": [], "syntax_valid": False, "clean_pass": False, "final_pass": False, "repair_attempted": False,
            "errors": [],
        }
        broken_diag = None
        if task["category"] == "repair_1step":
            bdir = raw_work / (tid + "_broken")
            shutil.rmtree(bdir, ignore_errors=True)
            bdir.mkdir(parents=True)
            (bdir / "broken.prism").write_text(task.get("broken_source", ""), encoding="utf-8", newline="\n")
            cp = subprocess.run([prism, "check", str(bdir / "broken.prism"), "--profile", task["profile"], "--lib-dir", lib_dir, "--diag-mode", "compact"],
                                cwd=str(bdir), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
            broken_diag = {"diag": (cp.stdout or cp.stderr).strip()[-2500:]}
            shutil.rmtree(bdir, ignore_errors=True)
        grammar = grammars[task["profile"]]
        messages = build_prompt(task, broken_diag)
        call = call_model(args.base_url, args.model, messages, grammar, args.max_tokens, args.timeout, args.api_key)
        entry["calls"].append({"attempt": 1, **{k: call.get(k) for k in ("ok", "finish_reason", "prompt_tokens", "completion_tokens", "predicted_per_second", "predicted_ms", "elapsed_sec", "error", "detail", "reasoning_present")}})
        source = extract_prism(call.get("content", ""))
        if not call.get("ok"):
            entry["errors"].append(f"request1: {call.get('error')}")
        elif not source.strip():
            entry["errors"].append("empty output")
        else:
            val = validate_attempt(task, source, prism, lib_dir, work_root, rustc)
            entry["syntax_valid"] = bool(val["syntax_valid"])
            entry["clean_pass"] = bool(val["ok"])
            entry["attempt1_error"] = val.get("error")
            entry["attempt1_error_codes"] = val.get("error_codes")
            if not val["ok"] and task["category"] != "repair_1step" and not args.no_repair:
                diag = diagnose_candidate(source, task["profile"], prism, lib_dir, raw_work / (tid + "_diag"), val)
                rep_msgs = build_repair_prompt(task, source, diag)
                entry["repair_attempted"] = True
                call2 = call_model(args.base_url, args.model, rep_msgs, grammar, args.max_tokens, args.timeout, args.api_key)
                entry["calls"].append({"attempt": 2, **{k: call2.get(k) for k in ("ok", "finish_reason", "prompt_tokens", "completion_tokens", "predicted_per_second", "predicted_ms", "elapsed_sec", "error", "detail", "reasoning_present")}})
                source2 = extract_prism(call2.get("content", ""))
                if not call2.get("ok"):
                    entry["errors"].append(f"request2: {call2.get('error')}")
                elif not source2.strip():
                    entry["errors"].append("empty repair output")
                else:
                    val2 = validate_attempt(task, source2, prism, lib_dir, work_root, rustc)
                    entry["attempt2_error"] = val2.get("error")
                    entry["attempt2_error_codes"] = val2.get("error_codes")
                    entry["repair_pass"] = bool(val2["ok"])
            entry["final_pass"] = bool(entry["clean_pass"] or entry.get("repair_pass") or (task["category"] == "repair_1step" and entry["clean_pass"]))
        # cleanup raw diag dirs
        shutil.rmtree(raw_work / (tid + "_diag"), ignore_errors=True)
        entry["elapsed_sec"] = round(time.time() - t0, 3)
        doc["tasks"][tid] = entry
        doc["updated_utc"] = utcnow()
        doc["summary"] = summarize_result(doc)
        save_doc(out, doc)
        status = "PASS" if entry["final_pass"] else ("CLEAN" if entry["clean_pass"] else "fail")
        print(f"[{idx}/{len(tasks)}] {tid} {entry['category']} syntax={entry['syntax_valid']} clean={entry['clean_pass']} final={entry['final_pass']} {status}", flush=True)
    doc["summary"] = summarize_result(doc)
    save_doc(out, doc)
    print("SUMMARY", json.dumps(doc["summary"], ensure_ascii=False))
    return 0


def merge_results(paths: list[str], out: Path) -> int:
    models = []
    for p in paths:
        doc = json.loads(Path(p).read_text(encoding="utf-8"))
        if "summary" not in doc or not doc.get("tasks"):
            raise SystemExit(f"result file has no data: {p}")
        models.append({
            "model_label": doc.get("model_label"),
            "model_name": doc.get("model_name"),
            "summary": doc.get("summary"),
            "tasks": doc.get("tasks"),
        })
    merged = {
        "benchmark": "PrismBench v1.0",
        "created_utc": utcnow(),
        "models": {m["model_label"]: {"model_name": m["model_name"], "summary": m["summary"], "tasks": m["tasks"]} for m in models},
        "summary_table": {
            m["model_label"]: {
                "syntax_gbnf_valid_pct": m["summary"].get("syntax_valid_pct"),
                "clean_pass_at_1_pct": m["summary"].get("clean_pass_at_1_pct"),
                "pass_at_1_plus_repair_pct": m["summary"].get("pass_at_1_plus_repair_pct"),
                "tok_s_mean": m["summary"].get("tok_s_mean"),
                "tok_s_median": m["summary"].get("tok_s_median"),
                "per_category": m["summary"].get("per_category"),
                "grokking": m["summary"].get("grokking"),
            }
            for m in models
        },
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(merged, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(merged["summary_table"], ensure_ascii=False, indent=2))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--tasks", default=str(gen.ROOT / "benchmarks" / "prismbench_v1" / "tasks.jsonl"))
    ap.add_argument("--out", required=True)
    ap.add_argument("--base-url", default="http://127.0.0.1:18080")
    ap.add_argument("--model", default="model")
    ap.add_argument("--model-label", default="model")
    ap.add_argument("--grammar-dir", default=str(gen.ROOT))
    ap.add_argument("--prism-bin", default=str(gen.ROOT / "target" / "release" / ("prism.exe" if os.name == "nt" else "prism")))
    ap.add_argument("--lib-dir", default=str(gen.ROOT / "stdlib"))
    ap.add_argument("--work-root", default=str(gen.ROOT / "benchmarks" / ".runner_work"))
    ap.add_argument("--api-key", default=None)
    ap.add_argument("--max-tokens", type=int, default=1536)
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--resume", action="store_true")
    ap.add_argument("--no-repair", action="store_true")
    ap.add_argument("--merge-inputs", nargs="*")
    args = ap.parse_args()
    if args.merge_inputs:
        return merge_results(args.merge_inputs, Path(args.out))
    return run_one(args)


if __name__ == "__main__":
    raise SystemExit(main())
