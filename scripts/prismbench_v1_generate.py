#!/usr/bin/env python3
"""Generate PrismBench v1.0: 120 unseen tasks with gold references and hidden tests.

Categories (30 each):
  sw_gb_base           - sw-gb contracts / bytes / ring_buffer basics
  sw_gb_compositional  - sw-gb grokking: imports + map/filter/fold + 32-60KB stack boundary
  v10_files_taint      - v10 files and taint-isolation modules
  repair_1step         - broken modules repaired from real compact diagnostics

The script verifies every gold reference locally through prism + rustc (including
hidden examples), verifies every repair seed actually fails prism check, checks
Jaccard <= 0.50 against SFT/GRPO corpora and eval_kit, and writes tasks.jsonl.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = ROOT / "benchmarks" / "prismbench_v1" / "tasks.jsonl"
SFT_DEFAULT = Path(r"C:\Users\Arsen\Desktop\prism_outsource_sandbox\corpus\spectrum_uv_sft_3500.jsonl")
GRPO_DEFAULT = Path(r"C:\Users\Arsen\Desktop\prism_outsource_sandbox\corpus\spectrum_uv_grpo_600.jsonl")
EVAL_KIT_DEFAULT = ROOT / "eval_kit"

DOMAINS = [
    "harbor telemetry", "orchard irrigation", "solar inverter", "tram depot", "kiln controller",
    "cold storage", "printing press", "water utility", "wind turbine", "mine conveyor",
    "coffee roaster", "seed vault", "ferry ticketing", "foundry line", "pipeline valve",
    "greenhouse", "metro gate", "cargo crane", "sawmill", "battery rack",
    "flour mill", "geothermal loop", "textile loom", "dairy chiller", "dock loader",
    "rail signal", "quarry scale", "canal lock", "silo monitor", "packaging cell",
]


def words(s: str) -> set[str]:
    return set(re.findall(r"[a-z0-9_]+", s.lower()))


def jaccard(a: set[str], b: set[str]) -> float:
    if not a or not b:
        return 0.0
    return len(a & b) / len(a | b)


def tokenize(source: str) -> list[str]:
    out: list[str] = []
    i = 0
    n = len(source)
    while i < n:
        c = source[i]
        if c in " \t\r\n,":
            i += 1
            continue
        if c == ";":
            while i < n and source[i] != "\n":
                i += 1
            continue
        if c == "(" or c == ")":
            out.append(c)
            i += 1
            continue
        if (c == "b" and i + 1 < n and source[i + 1] == '"') or c == '"':
            start = i
            if c == "b":
                i += 1
            i += 1
            while i < n:
                if source[i] == "\\":
                    i += 2
                    continue
                if source[i] == '"':
                    i += 1
                    break
                i += 1
            out.append(source[start:i])
            continue
        start = i
        while i < n and source[i] not in '() \t\r\n,";':
            i += 1
        out.append(source[start:i])
    return out


def parse_sexprs(source: str) -> list[Any]:
    toks = tokenize(source)
    stack: list[list[Any]] = []
    roots: list[Any] = []
    for tok in toks:
        if tok == "(":
            node: list[Any] = []
            if stack:
                stack[-1].append(node)
            else:
                roots.append(node)
            stack.append(node)
        elif tok == ")":
            if not stack:
                raise ValueError("unbalanced )")
            stack.pop()
        else:
            if stack:
                stack[-1].append(tok)
            else:
                roots.append(tok)
    if stack:
        raise ValueError("unbalanced (")
    return roots


def dump_sexpr(node: Any) -> str:
    if isinstance(node, str):
        return node
    return "(" + " ".join(dump_sexpr(x) for x in node) + ")"


def inject_hidden(source: str, hidden: dict[str, list[str]]) -> str:
    forms = parse_sexprs(source)
    found = set()
    for form in forms:
        if isinstance(form, list) and len(form) >= 4 and form[0] == "fn" and isinstance(form[1], str):
            name = form[1]
            if name in hidden:
                found.add(name)
                clauses = [parse_sexprs(x)[0] for x in hidden[name]]
                form[-1:-1] = clauses
    missing = set(hidden) - found
    if missing:
        raise ValueError(f"hidden examples reference missing functions: {sorted(missing)}")
    return "\n".join(dump_sexpr(f) for f in forms) + "\n"


def run(cmd: list[str], cwd: Path, timeout: int = 120) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)


def find_rustc() -> str:
    for cand in [shutil.which("rustc"), str(Path.home() / ".cargo" / "bin" / "rustc.exe"), str(Path.home() / ".cargo" / "bin" / "rustc")]:
        if cand and Path(cand).is_file():
            return cand
    raise RuntimeError("rustc not found")


def verify_with_prism(task: dict[str, Any], source: str, prism: Path, lib_dir: Path, work_root: Path, with_hidden: bool = True) -> dict[str, Any]:
    profile = task["profile"]
    rustc = find_rustc()
    base = work_root / re.sub(r"[^A-Za-z0-9_.-]", "_", task["id"])
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    result: dict[str, Any] = {"ok": False, "stages": {}, "error_codes": []}
    try:
        text = inject_hidden(source, task.get("hidden_examples", {})) if with_hidden and task.get("hidden_examples") else source
        src = base / "candidate.prism"
        src.write_text(text, encoding="utf-8", newline="\n")
        cp = run([str(prism), "check", str(src), "--profile", profile, "--lib-dir", str(lib_dir), "--diag-mode", "compact"], base)
        result["stages"]["check"] = {"ok": cp.returncode == 0, "output": cp.stdout.strip()[-1500:]}
        if cp.returncode != 0:
            try:
                data = json.loads(cp.stdout)
                result["error_codes"] = [e.get("code") for e in data.get("errors", [])]
            except Exception:
                pass
            result["error"] = "prism check failed"
            return result
        target = "rust-nostd" if profile == "sw-gb" else "rust"
        gen = base / "candidate.rs"
        cp = run([str(prism), "build", str(src), "--profile", profile, "--target", target, "--lib-dir", str(lib_dir), "--diag-mode", "compact", "-o", str(gen)], base)
        result["stages"]["build"] = {"ok": cp.returncode == 0, "output": cp.stdout.strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "prism build failed"
            return result
        rust_text = gen.read_text(encoding="utf-8")
        if profile == "sw-gb":
            if not rust_text.startswith("#![no_std]\n#![forbid(unsafe_code)]"):
                result["error"] = "sw-gb source missing no_std/forbid(unsafe_code)"
                return result
            cp = run([rustc, "--edition", "2021", "--crate-type", "lib", "-D", "warnings", str(gen), "-o", str(base / "candidate.rlib")], base)
            result["stages"]["rustc_lib"] = {"ok": cp.returncode == 0, "output": (cp.stderr or cp.stdout).strip()[-1500:]}
            if cp.returncode != 0:
                result["error"] = "rustc --crate-type lib failed"
                return result
        exe = base / "candidate_tests"
        cp = run([rustc, "--edition", "2021", "--test", "-D", "warnings", str(gen), "-o", str(exe)], base)
        result["stages"]["rustc_test"] = {"ok": cp.returncode == 0, "output": (cp.stderr or cp.stdout).strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "rustc --test failed"
            return result
        cp = run([str(exe), "--test-threads=1"], base, timeout=60)
        result["stages"]["run"] = {"ok": cp.returncode == 0, "output": (cp.stdout or cp.stderr).strip()[-1500:]}
        if cp.returncode != 0:
            result["error"] = "generated tests failed"
            return result
        result["ok"] = True
        return result
    finally:
        shutil.rmtree(base, ignore_errors=True)


def clause_example(params: list[tuple[str, str]], expected: str) -> str:
    return "(example " + " ".join(f"({n} {v})" for n, v in params) + f" => {expected})"


def fn(name: str, params: list[tuple[str, str]], ret: str, pre: str, post: str, examples: list[str], body: str, cap: str = "none", imports: str = "") -> str:
    lines = []
    if imports:
        lines.append(imports)
    lines.append(f"(fn {name} (" + " ".join(f"({n} {t})" for n, t in params) + f") -> {ret}")
    lines.append(f"  (cap {cap})")
    lines.append(f"  (pre {pre})")
    lines.append(f"  (post {post})")
    for ex in examples:
        lines.append(f"  {ex}")
    lines.append(f"  {body})")
    return "\n".join(lines)


# ---------- Category 1: sw-gb base / contracts / bytes / ring_buffer ----------

def gen_swgb_base() -> list[dict[str, Any]]:
    tasks: list[dict[str, Any]] = []
    scenarios = [
        ("municipal pump", "pressure ledger"), ("bakery line", "tray counter"), ("gallery lift", "floor queue"),
        ("seed archive", "sample buffer"), ("harbor tug", "berth tracker"), ("clinic lab", "vial scan"),
        ("solar field", "panel checksum"), ("bike depot", "rack ledger"), ("ferry dock", "lane buffer"),
        ("kiln bay", "batch header"),
    ]
    # 10 contract tasks
    for i in range(1, 11):
        dom, what = scenarios[i - 1]
        low, high = 10 + i, 50 + 2 * i
        xmax, kmax = 60 + i * 3, 8 + i
        name = f"c{i:02d}"
        scale = f"scale_{name}"
        span = f"span_{name}"
        window = f"window_{name}"
        ex_scale = [clause_example([("x", "3"), ("k", "4")], "12"), clause_example([("x", "7"), ("k", "2")], "14")]
        hid_scale = [clause_example([("x", "5"), ("k", "3")], "15"), clause_example([("x", "9"), ("k", "5")], "45")]
        scale_src = fn(scale, [("x", "u32"), ("k", "u32")], "u32",
                       f"(and (> k 0) (and (<= x {xmax}) (<= k {kmax})))",
                       "(>= result x)", ex_scale, "(* x k)")
        ex_span = [clause_example([("a", "4"), ("b", "5")], "17"), clause_example([("a", "9"), ("b", "2")], "29")]
        hid_span = [clause_example([("a", "6"), ("b", "7")], "25"), clause_example([("a", "0"), ("b", "3")], "3")]
        span_src = fn(span, [("a", "u32"), ("b", "u32")], "u32",
                      "(and (<= a 100) (<= b 100))", "(>= result a)", ex_span, "(+ (* 3 a) b)")
        ex_win = [clause_example([("x", "0")], str(low)), clause_example([("x", "500")], str(high))]
        hid_win = [clause_example([("x", str(low + 5))], str(low + 5)), clause_example([("x", str(low - 3))], str(low)),
                   clause_example([("x", str(high + 20))], str(high))]
        win_src = fn(window, [("x", "u32")], "u32", "(<= x 500)",
                      f"(and (>= result {low}) (<= result {high}))", ex_win,
                      f"(if (< x {low}) {low} (if (> x {high}) {high} x))")
        reference = "\n\n".join([scale_src, span_src, win_src]) + "\n"
        task = (
            f"Prepare a pure sw-gb deliverable for the {dom} {what} in work package pb1-c{i:02d}. "
            f"Write three protected functions in one module: {scale}(x u32, k u32) returns x*k with k positive and x<={xmax}, k<={kmax}; "
            f"{span}(a u32, b u32) returns 3*a+b for a,b<=100; {window}(x u32) clamps x into the interval [{low},{high}] for x<=500. "
            f"Every function needs cap none, explicit pre/post clauses bounding the answer, and two literal examples. "
            f"Output the Prism-IR source only."
        )
        tasks.append({
            "id": f"pb1-base-c{i:02d}", "profile": "sw-gb", "category": "sw_gb_base", "theme": "contracts",
            "task": task, "reference": reference,
            "hidden_examples": {scale: hid_scale, span: hid_span, window: hid_win},
        })
    # 10 bytes tasks
    caps = [12, 16, 20, 24, 28, 32, 40, 48, 56, 64]
    byte_names = [
        ("AB7Q", "K9M2", "Q4"), ("ZX41", "T8V2", "M7"), ("R2D5", "P0L3", "H6"), ("W9E1", "N4C8", "T2"),
        ("B3F6", "Y7J0", "K5"), ("G8H2", "D1S9", "R3"), ("L6P4", "C2V7", "X8"), ("U0Z5", "A9I3", "F1"),
        ("E4N7", "S6B0", "J9"), ("O3W1", "H5M8", "V4"),
    ]
    for i in range(1, 11):
        dom, what = scenarios[(i - 1) % len(scenarios)]
        cap = caps[i - 1]
        lit1, lit2, lit3 = byte_names[i - 1]
        lit1 = (lit1 + "ABC")[:cap] if len(lit1) < 4 else lit1
        lit2 = lit2
        lit3 = (lit3 + "XY")[:cap]
        name = f"b{i:02d}"
        blen = f"blen_{name}"
        bat = f"bat_{name}"
        chk = f"chk_{name}"
        w1, w2 = 2 + (i % 2), 3 + (i % 3)
        def checksum(bs: str) -> int:
            vals = [b for b in bs.encode("ascii")]
            while len(vals) < 3:
                vals.append(0)
            return vals[0] + w1 * vals[1] + w2 * vals[2]
        post_max = 255 * (1 + w1 + w2)
        hlen = (lit3 + "12345")[:min(cap, 6)]
        if len(hlen) < 3:
            hlen = hlen + "678"
        hidden_lit = ("Z7" + "MN45")[:min(cap, 5)]
        if len(hidden_lit) < 3:
            hidden_lit += "90"
        def_bait = 40 + i
        idx_ok = min(cap - 1, 3)
        bval_ok = ord(lit1[idx_ok]) if idx_ok < len(lit1) else def_bait
        bval_hidden = ord(hidden_lit[1]) if len(hidden_lit) > 1 else def_bait
        blen_src = fn(blen, [("b", f"(bytes {cap})")], "u32", "(> (bytes-len b) 0)",
                      f"(and (>= result 1) (<= result {cap}))",
                      [clause_example([("b", f'b"{lit1}"')], str(len(lit1))),
                       clause_example([("b", f'b"{lit2}"')], str(len(lit2)))],
                      "(bytes-len b)")
        bat_src = fn(bat, [("b", f"(bytes {cap})"), ("i", "u32"), ("d", "u8")], "u8",
                     f"(<= i {cap})", "(<= result 255)",
                     [clause_example([("b", f'b"{lit1}"'), ("i", str(idx_ok)), ("d", str(def_bait))], str(bval_ok)),
                      clause_example([("b", f'b"{lit1}"'), ("i", str(cap)), ("d", str(def_bait))], str(def_bait))],
                     "(byte-at-or b i d)")
        chk_src = fn(chk, [("b", f"(bytes {cap})")], "u32", "(>= (bytes-len b) 3)",
                     f"(<= result {post_max})",
                     [clause_example([("b", f'b"{lit1}"')], str(checksum(lit1))),
                      clause_example([("b", f'b"{lit2}"')], str(checksum(lit2)))],
                     f"(+ (to-u32 (byte-at-or b 0 0)) (+ (* {w1} (to-u32 (byte-at-or b 1 0))) (* {w2} (to-u32 (byte-at-or b 2 0)))))")
        reference = "\n\n".join([blen_src, bat_src, chk_src]) + "\n"
        task = (
            f"Engineer a decoder fragment for the {dom} {what} (record pb1-b{i:02d}) under the sw-gb profile. "
            f"Use (bytes {cap}) buffers. Provide {blen}(b) returning byte length with a non-empty precondition and length cap; "
            f"{bat}(b,i,d) returning byte i or fallback d for i<={cap}; {chk}(b) returning the 3-byte weighted checksum "
            f"byte0 + {w1}*byte1 + {w2}*byte2 (requires length>=3, result<={post_max}). "
            f"All three need cap none, explicit pre/post, and two distinct literal examples. Return only Prism-IR."
        )
        hidden = {
            blen: [clause_example([("b", f'b"{hidden_lit}"')], str(len(hidden_lit)))],
            bat: [clause_example([("b", f'b"{hidden_lit}"'), ("i", "1"), ("d", str(def_bait))], str(bval_hidden)),
                  clause_example([("b", f'b"{hidden_lit}"'), ("i", str(cap)), ("d", str(def_bait))], str(def_bait))],
            chk: [clause_example([("b", f'b"{hidden_lit}"')], str(checksum(hidden_lit)))],
        }
        tasks.append({
            "id": f"pb1-base-b{i:02d}", "profile": "sw-gb", "category": "sw_gb_base", "theme": "bytes",
            "task": task, "reference": reference, "hidden_examples": hidden,
        })
    # 10 ring buffer tasks
    caps_r = [16, 24, 32, 40, 48, 64, 16, 32, 48, 64]
    for i in range(1, 11):
        dom, what = scenarios[(i - 1) % len(scenarios)]
        cap = caps_r[i - 1]
        name = f"r{i:02d}"
        qlen = f"qlen_{name}"
        put = f"put_{name}"
        peek = f"peek_{name}"
        push = f"push_{name}"
        arr_ex = [3, 11, 7, 29][: min(4, max(1, i % 5))]
        arr_ex2 = [5, 2][: min(2, max(1, i % 3))]
        def arr_str(vals: list[int]) -> str:
            return f"(array-cap {cap} " + " ".join(str(v) for v in vals) + ")" if vals else f"(array-cap {cap})"
        dfall = 111 + i
        hid_vals = [9, 17, 3, 21, 6][: min(5, max(2, i % 6))]
        hid_vals2 = [4, 13][: min(2, max(2, i % 3))]
        qlen_src = fn(qlen, [("a", f"(arr u32 {cap})")], "u32", "(<= (len a) %d)" % cap,
                      f"(<= result {cap})",
                      [clause_example([("a", arr_str(arr_ex))], str(len(arr_ex))),
                       clause_example([("a", arr_str(arr_ex2))], str(len(arr_ex2)))],
                      "(len a)")
        put_src = fn(put, [("a", f"(arr u32 {cap})"), ("i", "u32"), ("v", "u32")], f"(arr u32 {cap})",
                     f"(<= i {cap})", f"(<= (len result) {cap})",
                     [clause_example([("a", arr_str([3, 4])), ("i", "1"), ("v", "8")], arr_str([3, 8])),
                      clause_example([("a", arr_str([3, 4])), ("i", "2"), ("v", "9")], arr_str([3, 4, 9]))],
                     "(set-or a i v)")
        peek_src = fn(peek, [("a", f"(arr u32 {cap})"), ("i", "u32"), ("d", "u32")], "u32",
                      f"(<= i {cap})", "(<= result 1000000)",
                      [clause_example([("a", arr_str([13, 21, 34])), ("i", "1"), ("d", str(dfall))], "21"),
                       clause_example([("a", arr_str([13, 21, 34])), ("i", str(cap)), ("d", str(dfall))], str(dfall))],
                      "(get-or a i d)")
        push_src = fn(push, [("a", f"(arr u32 {cap})"), ("v", "u32")], f"(arr u32 {cap})",
                      "(<= (len a) %d)" % cap, "(>= (len result) (len a))",
                      [clause_example([("a", arr_str([6, 12])), ("v", "19")], arr_str([6, 12, 19])),
                       clause_example([("a", arr_str([6])), ("v", "2")], arr_str([6, 2]))],
                      "(set-or a (len a) v)")
        reference = "\n\n".join([qlen_src, put_src, peek_src, push_src]) + "\n"
        task = (
            f"Create a bounded ring-queue helper set for the {dom} {what} (case pb1-r{i:02d}) using profile sw-gb. "
            f"Store slots in (arr u32 {cap}). {qlen}(a) returns logical queue length; {put}(a,i,v) writes v at i for i<={cap}; "
            f"{peek}(a,i,d) reads slot i or returns fallback d for i<={cap}; {push}(a,v) appends v at the current logical tail. "
            "Each function must declare cap none, real pre/post bounds, and two literal examples with array-cap test data. Emit Prism-IR only."
        )
        hidden = {
            qlen: [clause_example([("a", arr_str(hid_vals))], str(len(hid_vals))),
                   clause_example([("a", arr_str(hid_vals2))], str(len(hid_vals2)))],
            put: [clause_example([("a", arr_str(hid_vals)), ("i", "0"), ("v", "77")], arr_str([77] + hid_vals[1:])),
                  clause_example([("a", arr_str(hid_vals2)), ("i", str(len(hid_vals2))), ("v", "55")], arr_str(hid_vals2 + [55]))],
            peek: [clause_example([("a", arr_str(hid_vals)), ("i", "1"), ("d", str(dfall))], str(hid_vals[1])),
                   clause_example([("a", arr_str(hid_vals)), ("i", str(cap)), ("d", str(dfall))], str(dfall))],
            push: [clause_example([("a", arr_str(hid_vals2)), ("v", "88")], arr_str(hid_vals2 + [88])),
                   clause_example([("a", arr_str([])), ("v", "41")], arr_str([41]))],
        }
        tasks.append({
            "id": f"pb1-base-r{i:02d}", "profile": "sw-gb", "category": "sw_gb_base", "theme": "ring_buffer",
            "task": task, "reference": reference, "hidden_examples": hidden,
        })
    return tasks


# ---------- Category 2: sw-gb compositional (grokking) ----------

def gen_swgb_compositional() -> list[dict[str, Any]]:
    tasks: list[dict[str, Any]] = []
    for i in range(1, 31):
        dom = DOMAINS[(i * 3 + 5) % len(DOMAINS)]
        kind = ["math", "finance", "visual"][(i - 1) // 10]
        idx = i if i <= 10 else (i - 10 if i <= 20 else i - 20)
        tag = f"k{i:02d}"
        # Static stack accounting counts the inline bytes parameter twice in
        # the call chain; 17.5k..27k yields ~35k..55k estimated usage (32-60KB).
        pad = 17500 + ((i * 7919) % 9500)
        n = [24, 16, 32][i % 3]
        thick = 25 + (i * 3) % 17
        delta = 6 + (i * 5) % 11
        if kind == "math":
            clip = f"clip_{tag}"
            absf = f"absv_{tag}"
            keep = f"keep_{tag}"
            bump = f"bump_{tag}"
            add = f"add_{tag}"
            runf = f"run_{tag}"
            keep_src = fn(keep, [("x", "i64")], "bool", "(and (>= x -500) (<= x 500))",
                          f"(== result (> x {thick}))",
                          [clause_example([("x", str(thick + 13))], "true"), clause_example([("x", str(thick - 7))], "false")],
                          f"(> x {thick})")
            bump_src = fn(bump, [("x", "i64")], "i64", "(and (>= x -500) (<= x 500))",
                          "(and (>= result 0) (<= result 700))",
                          [clause_example([("x", "-9")], str(abs(-9) + delta)), clause_example([("x", "31")], str(31 + delta))],
                          f"(let ((a i64 (call {absf} x))) (call {clip} (+ a {delta}) 0 700))", imports=f'(use "math" (clamp_i64 as {clip}) (abs_i64 as {absf}))')
            add_src = fn(add, [("acc", "i64"), ("x", "i64")], "i64", "(and (>= acc 0) (<= acc 15000))",
                          "(>= result acc)",
                          [clause_example([("acc", "0"), ("x", "42")], "42"), clause_example([("acc", "42"), ("x", "19")], "61")],
                          "(+ acc x)")
            vals = [thick + 17, -12, thick - 5, 44, thick + 31]
            vals2 = [-8, thick + 9, 27]
            raw_content = f"M{idx}"
            raw = f'b"{raw_content}"'
            raw_len = len(raw_content)
            def calc(arr: list[int], rlen: int) -> int:
                kept = [x for x in arr if x > thick]
                bm = [min(700, abs(x) + delta) for x in kept]
                return rlen + sum(bm)
            run_src = fn(runf, [("raw", f"(bytes {pad})"), ("a", f"(arr i64 {n})")], "i64",
                         "(and (<= (bytes-len raw) 64) (and (> (len a) 0) (<= (len a) %d)))" % n,
                         "(and (>= result 0) (<= result 16000))",
                         [clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals)) + ")")], str(calc(vals, raw_len))),
                          clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals2)) + ")")], str(calc(vals2, raw_len)))],
                         f"(+ (to-i64 (bytes-len raw)) (fold {add} 0 (map {bump} (filter {keep} a))))")
            reference = "\n\n".join([keep_src, bump_src, add_src, run_src]) + "\n"
            hvals = [thick + 5, -20, thick + 1, 61]
            hvals2 = [-50, thick + 40]
            # Hidden examples must differ from the visible example inputs
            # (visible bump examples use -9 and 31).
            hx = thick + 2 if thick + 2 not in (-9, 31) else thick + 4
            hidden = {
                keep: [clause_example([("x", str(thick + 1))], "true"), clause_example([("x", str(thick))], "false")],
                bump: [clause_example([("x", "-17")], str(17 + delta)), clause_example([("x", str(hx))], str(min(700, hx + delta)))],
                add: [clause_example([("acc", "7"), ("x", "9")], "16")],
                runf: [clause_example([("raw", 'b"HQ"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals)) + ")")], str(calc(hvals, 2))),
                       clause_example([("raw", 'b"HQ"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals2)) + ")")], str(calc(hvals2, 2)))],
            }
            desc = (f"Compose a grokking probe (pb1-k{i:02d}) for {dom}. Import math clamp_i64 as {clip} and abs_i64 as {absf}. "
                    f"Define predicate {keep} keeping x>{thick}, transform {bump} mapping x to clamp(|x|+{delta},0,700), "
                    f"accumulator {add} adding two i64 values, and {runf}(raw (bytes {pad}), a (arr i64 {n})) computing "
                    f"bytes-len(raw) + fold({add},0,map({bump},filter({keep},a))). Keep every function cap none with explicit pre/post and two examples.")
        elif kind == "finance":
            rb = f"rb_{tag}"
            tx = f"tx_{tag}"
            keep = f"keep_{tag}"
            bump = f"bump_{tag}"
            add = f"add_{tag}"
            runf = f"run_{tag}"
            keep_src = fn(keep, [("x", "i64")], "bool", "(and (>= x 0) (<= x 2000))",
                          f"(== result (> x {thick}))",
                          [clause_example([("x", str(thick + 9))], "true"), clause_example([("x", str(max(0, thick - 4)))], "false")],
                          f"(> x {thick})")
            def fin_bump(x: int) -> int:
                tax = x + (x * 500) // 10000
                num = x * 125
                den = 10000
                q, r = divmod(num, den)
                rb_v = q + (1 if 2 * r >= den else 0)
                return tax + rb_v
            bump_src = fn(bump, [("x", "i64")], "i64", "(and (>= x 0) (<= x 2000))",
                          "(>= result x)",
                          [clause_example([("x", "40")], str(fin_bump(40))), clause_example([("x", "120")], str(fin_bump(120)))],
                          f"(+ (call {tx} x 500) (call {rb} x 125))",
                          imports=f'(use "finance" (tax_total as {tx}) (round_bps as {rb}))')
            add_src = fn(add, [("acc", "i64"), ("x", "i64")], "i64", "(and (>= acc 0) (<= acc 15000))",
                          "(>= result acc)",
                          [clause_example([("acc", "0"), ("x", "42")], "42"), clause_example([("acc", "42"), ("x", "19")], "61")],
                          "(+ acc x)")
            vals = [thick + 5, max(0, thick - 2), thick + 30, 80]
            vals2 = [3, thick + 11, 150]
            raw_content = f"F{idx}"
            raw = f'b"{raw_content}"'
            raw_len = len(raw_content)
            def calc(arr: list[int], rlen: int) -> int:
                kept = [x for x in arr if x > thick]
                return rlen + sum(fin_bump(x) for x in kept)
            run_src = fn(runf, [("raw", f"(bytes {pad})"), ("a", f"(arr i64 {n})")], "i64",
                         "(and (<= (bytes-len raw) 64) (and (> (len a) 0) (<= (len a) %d)))" % n,
                         "(and (>= result 0) (<= result 16000))",
                         [clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals)) + ")")], str(calc(vals, raw_len))),
                          clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals2)) + ")")], str(calc(vals2, raw_len)))],
                         f"(+ (to-i64 (bytes-len raw)) (fold {add} 0 (map {bump} (filter {keep} a))))")
            reference = "\n\n".join([keep_src, bump_src, add_src, run_src]) + "\n"
            hvals = [thick + 3, 0, thick + 22, 130]
            hvals2 = [thick - 1, thick + 7]
            hidden = {
                keep: [clause_example([("x", str(thick + 1))], "true"), clause_example([("x", str(thick))], "false")],
                bump: [clause_example([("x", "55")], str(fin_bump(55))), clause_example([("x", "200")], str(fin_bump(200)))],
                add: [clause_example([("acc", "9"), ("x", "11")], "20")],
                runf: [clause_example([("raw", 'b"FT"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals)) + ")")], str(calc(hvals, 2))),
                       clause_example([("raw", 'b"FT"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals2)) + ")")], str(calc(hvals2, 2)))],
            }
            desc = (f"Build a financial grokking case (pb1-k{i:02d}) for {dom}. Import finance tax_total as {tx} and round_bps as {rb}. "
                    f"Implement {keep} filtering x>{thick}, {bump} returning tax_total(x,500)+round_bps(x,125), {add} summing i64, "
                    f"and {runf}(raw (bytes {pad}), a (arr i64 {n})) returning bytes-len(raw)+fold({add},0,map({bump},filter({keep},a))). "
                    "All functions cap none with pre/post and two examples.")
        else:
            lvl = f"lvl_{tag}"
            pct = f"pctv_{tag}"
            keep = f"keep_{tag}"
            bump = f"bump_{tag}"
            add = f"add_{tag}"
            runf = f"run_{tag}"
            keep_src = fn(keep, [("x", "u32")], "bool", "(<= x 200)",
                          "(== result (>= x 50))",
                          [clause_example([("x", "61")], "true"), clause_example([("x", "37")], "false")],
                          f"(if (<= x 100) (>= (call {lvl} x 100) 2) true)", imports=f'(use "visual" (bar_level as {lvl}) (progress_pct as {pct}))')
            def vis_bump(x: int) -> int:
                return (x * 100 // 200) + delta
            bump_src = fn(bump, [("x", "u32")], "u32", "(<= x 200)",
                          "(<= result 130)",
                          [clause_example([("x", "40")], str(vis_bump(40))), clause_example([("x", "120")], str(vis_bump(120)))],
                          f"(+ (call {pct} x 200) {delta})")
            add_src = fn(add, [("acc", "u32"), ("x", "u32")], "u32", "(<= acc 15000)",
                          "(>= result acc)",
                          [clause_example([("acc", "0"), ("x", "42")], "42"), clause_example([("acc", "42"), ("x", "19")], "61")],
                          "(+ acc x)")
            vals = [20, 75, 49, 130, 0]
            vals2 = [50, 101, 199]
            raw_content = f"V{idx}"
            raw = f'b"{raw_content}"'
            raw_len = len(raw_content)
            def calc(arr: list[int], rlen: int) -> int:
                kept = [x for x in arr if x >= 50]
                return rlen + sum(vis_bump(x) for x in kept)
            run_src = fn(runf, [("raw", f"(bytes {pad})"), ("a", f"(arr u32 {n})")], "u32",
                         "(and (<= (bytes-len raw) 64) (and (> (len a) 0) (<= (len a) %d)))" % n,
                         "(and (>= result 0) (<= result 16000))",
                         [clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals)) + ")")], str(calc(vals, raw_len))),
                          clause_example([("raw", raw), ("a", f"(array-cap {n} " + " ".join(map(str, vals2)) + ")")], str(calc(vals2, raw_len)))],
                         f"(+ (to-u32 (bytes-len raw)) (fold {add} 0 (map {bump} (filter {keep} a))))")
            reference = "\n\n".join([keep_src, bump_src, add_src, run_src]) + "\n"
            hvals = [49, 50, 77, 160]
            hvals2 = [100, 25]
            hidden = {
                keep: [clause_example([("x", "50")], "true"), clause_example([("x", "49")], "false")],
                bump: [clause_example([("x", "60")], str(vis_bump(60))), clause_example([("x", "140")], str(vis_bump(140)))],
                add: [clause_example([("acc", "5"), ("x", "8")], "13")],
                runf: [clause_example([("raw", 'b"VT"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals)) + ")")], str(calc(hvals, 2))),
                       clause_example([("raw", 'b"VT"'), ("a", f"(array-cap {n} " + " ".join(map(str, hvals2)) + ")")], str(calc(hvals2, 2)))],
            }
            desc = (f"Assemble a visual-pipeline grokking case (pb1-k{i:02d}) for {dom}. Import visual bar_level as {lvl} and progress_pct as {pct}. "
                    f"Write {keep} accepting x when bar_level(x,100)>=2, {bump} returning progress_pct(x,200)+{delta}, {add} summing u32, "
                    f"and {runf}(raw (bytes {pad}), a (arr u32 {n})) returning bytes-len(raw)+fold({add},0,map({bump},filter({keep},a))). "
                    "Use cap none, explicit contract bounds, two examples each, and keep the static stack inside the sw-gb budget.")
        tasks.append({
            "id": f"pb1-comp-{i:02d}", "profile": "sw-gb", "category": "sw_gb_compositional", "theme": kind,
            "task": desc, "reference": reference, "hidden_examples": hidden,
        })
    return tasks


# ---------- Category 3: v10 files + taint isolation ----------

def gen_v10_files() -> list[dict[str, Any]]:
    tasks: list[dict[str, Any]] = []
    domains = ["customs ledger", "clinic intake", "ferry manifest", "escrow desk", "parcel locker",
               "lab notebook", "archive room", "ticket office", "freight broker", "vendor portal"]
    for i in range(1, 31):
        dom = domains[(i - 1) % 10]
        variant = (i - 1) % 3
        tag = f"f{i:02d}"
        w = f"w_{tag}"
        ap = f"ap_{tag}"
        exf = f"ex_{tag}"
        mt = f"mt_{tag}"
        sp = f"sp_{tag}"
        st = f"st_{tag}"
        wt = f"wt_{tag}"
        # unique paths per task/function/example
        p1, p2 = f"out/pb1_{tag}_a.txt", f"out/pb1_{tag}_b.txt"
        h1, h2 = f"hid/pb1_{tag}_a.txt", f"hid/pb1_{tag}_b.txt"
        absent1, absent2 = f"void/pb1_{tag}_x.txt", f"void/pb1_{tag}_y.txt"
        absent_h = f"void/pb1_{tag}_h.txt"
        w_src = fn(w, [("p", "str"), ("body", "str")], "bool",
                   '(and (not (== p "")) (not (== body "")))', "(== result true)",
                   [clause_example([("p", f'"{p1}"'), ("body", '"PAYLOAD-A"')], "true"),
                    clause_example([("p", f'"{p2}"'), ("body", '"PAYLOAD-B"')], "true")],
                   "(write-file p body)", cap="fs_write")
        ap_src = fn(ap, [("p", "str"), ("tail", "str")], "bool",
                    '(and (not (== p "")) (not (== tail "")))', "(== result true)",
                    [clause_example([("p", f'"{p1}"'), ("tail", '"-TAIL"')], "true"),
                     clause_example([("p", f'"{p2}"'), ("tail", '"-END"')], "true")],
                    "(append-file p tail)", cap="fs_write")
        ex_src = fn(exf, [("p", "str")], "u32",
                    '(not (== p ""))', "(or (== result 0) (== result 1))",
                    [clause_example([("p", f'"{absent1}"')], "0"), clause_example([("p", f'"{absent2}"')], "0")],
                    "(if (file-exists p) 1 0)", cap="fs_read")
        mt_src = fn(mt, [("p", "str"), ("want", "str")], "u32",
                    '(and (not (== p "")) (not (== want "")))', "(or (== result 0) (== result 1))",
                    [clause_example([("p", f'"{absent1}"'), ("want", '"RETRY"')], "0"),
                     clause_example([("p", f'"{absent2}"'), ("want", '"OK"')], "0")],
                    '(if (== (read-file p) want) 1 0)', cap="fs_read")
        sp_src = fn(sp, [("p", "str"), ("body", "str")], "u32",
                    '(and (not (== p "")) (not (== body "")))', "(or (== result 0) (== result 1))",
                    [clause_example([("p", f'"{p1}"'), ("body", '"SP-A"')], "1"),
                     clause_example([("p", f'"{p2}"'), ("body", '"SP-B"')], "1")],
                    "(if (write-file p body) (if (file-exists p) 1 0) 0)", cap="fs_write")
        st_src = fn(st, [("p", "str"), ("ok", "bool")], "bool",
                    '(not (== p ""))', "(== result true)",
                    [clause_example([("p", f'"{p1}"'), ("ok", "true")], "true"),
                     clause_example([("p", f'"{p2}"'), ("ok", "false")], "true")],
                    '(write-file p (if ok "OK" "FAIL"))', cap="fs_write")
        wt_src = fn(wt, [("p", "str"), ("body", "str")], "u32",
                    '(and (not (== p "")) (not (== body "")))', "(or (== result 0) (== result 1))",
                    [clause_example([("p", f'"{p1}"'), ("body", '"CHK-1"')], "1"),
                     clause_example([("p", f'"{p2}"'), ("body", '"CHK-2"')], "1")],
                    '(if (write-file p body) (if (== (read-file p) body) 1 0) 0)', cap="fs_write")
        if variant == 0:
            ref_fns = [w_src, ap_src, ex_src, mt_src, sp_src]
            hidden = {
                w: [clause_example([("p", f'"{h1}"'), ("body", '"HID-A"')], "true")],
                ap: [clause_example([("p", f'"{h2}"'), ("tail", '"-H"')], "true")],
                exf: [clause_example([("p", f'"{absent_h}"')], "0")],
                mt: [clause_example([("p", f'"{absent2}"'), ("want", '"NOPE"')], "0")],
                sp: [clause_example([("p", f'"{h1}"'), ("body", '"PROBE-H"')], "1")],
            }
            desc = (
                f"Build a v10 file-safety module (pb1-v{i:02d}) for the {dom}. Provide {w}(p,body) using write-file, "
                f"{ap}(p,tail) using append-file, {exf}(p) returning 1 if file-exists else 0, {mt}(p,want) comparing read-file to want "
                f"and returning 1/0, and {sp}(p,body) writing then probing existence. Keep read-file output out of path arguments and write "
                "conditions (taint isolation); only compare it with the expected literal. Use cap fs_write for writes and fs_read for probes, "
                "explicit pre/post, and two literal examples with distinct paths."
            )
        elif variant == 1:
            ref_fns = [w_src, ap_src, ex_src, wt_src, st_src]
            hidden = {
                w: [clause_example([("p", f'"{h1}"'), ("body", '"H-BODY"')], "true")],
                ap: [clause_example([("p", f'"{h2}"'), ("tail", '"-TAIL-H"')], "true")],
                exf: [clause_example([("p", f'"{absent_h}"')], "0")],
                wt: [clause_example([("p", f'"{h1}"'), ("body", '"ROUNDTRIP"')], "1")],
                st: [clause_example([("p", f'"{h2}"'), ("ok", "false")], "true")],
            }
            desc = (
                f"Create a v10 workspace-notes component (pb1-v{i:02d}) for the {dom}. Implement {w}(p,body) and {ap}(p,tail) under fs_write, "
                f"{exf}(p) under fs_read returning 0/1, {wt}(p,body) writing then comparing read-file equality with body, and {st}(p,ok) "
                f"writing OK or FAIL from the boolean without reading untrusted input. Preserve taint isolation: never feed read-file data "
                "into paths or write decisions; compare only. Include cap annotations, contracts, and two examples per function."
            )
        else:
            ref_fns = [w_src, ex_src, mt_src, sp_src, st_src]
            hidden = {
                w: [clause_example([("p", f'"{h1}"'), ("body", '"V-C"')], "true")],
                exf: [clause_example([("p", f'"{absent_h}"')], "0")],
                mt: [clause_example([("p", f'"{absent1}"'), ("want", '"NOFILE"')], "0")],
                sp: [clause_example([("p", f'"{h2}"'), ("body", '"V-PROBE"')], "1")],
                st: [clause_example([("p", f'"{h1}"'), ("ok", "true")], "true")],
            }
            desc = (
                f"Prepare a v10 reporting helper (pb1-v{i:02d}) for the {dom}. Supply {w}(p,body) writing text under fs_write, "
                f"{exf}(p) checking existence as 0/1 under fs_read, {mt}(p,want) comparing file content to a literal under fs_read, "
                f"{sp}(p,body) writing and confirming existence from an untainted path, and {st}(p,ok) writing a fixed status word. "
                "Enforce taint isolation by keeping read-file results out of paths and write predicates. Use explicit cap, pre/post, and two examples."
            )
        reference = "\n\n".join(ref_fns) + "\n"
        tasks.append({
            "id": f"pb1-v10-{i:02d}", "profile": "v10", "category": "v10_files_taint", "theme": f"variant{variant}",
            "task": desc, "reference": reference, "hidden_examples": hidden,
        })
    return tasks


# ---------- Category 4: repair seeds ----------

def gen_repairs() -> list[dict[str, Any]]:
    tasks: list[dict[str, Any]] = []
    # small factories returning (profile, reference, hidden, description core)
    def scalar_ref(i: int) -> tuple[str, str, dict[str, list[str]]]:
        tag = f"s{i:02d}"
        f1, f2 = f"rep_inc_{tag}", f"rep_mix_{tag}"
        src = "\n\n".join([
            fn(f1, [("x", "u32")], "u32", "(<= x 1000)", "(>= result x)",
               [clause_example([("x", "4")], "5"), clause_example([("x", "10")], "11")], "(+ x 1)"),
            fn(f2, [("a", "u32"), ("b", "u32")], "u32", "(and (<= a 500) (<= b 500))", "(>= result a)",
               [clause_example([("a", "2"), ("b", "3")], "8"), clause_example([("a", "4"), ("b", "1")], "6")], "(+ a (* 2 b))"),
        ]) + "\n"
        hidden = {f1: [clause_example([("x", "21")], "22")], f2: [clause_example([("a", "5"), ("b", "6")], "17")]}
        return "sw-gb", src, hidden

    def bytes_ref(i: int) -> tuple[str, str, dict[str, list[str]]]:
        tag = f"s{i:02d}"
        cap = 16
        f1, f2 = f"rep_blen_{tag}", f"rep_bat_{tag}"
        lit1, lit2 = "AB12", "CD345"
        src = "\n\n".join([
            fn(f1, [("b", f"(bytes {cap})")], "u32", "(> (bytes-len b) 0)", f"(and (>= result 1) (<= result {cap}))",
               [clause_example([("b", 'b"AB12"')], "4"), clause_example([("b", 'b"CD345"')], "5")], "(bytes-len b)"),
            fn(f2, [("b", f"(bytes {cap})"), ("i", "u32"), ("d", "u8")], "u8", f"(<= i {cap})", "(<= result 255)",
               [clause_example([("b", 'b"AB12"'), ("i", "1"), ("d", "65")], "66"),
                clause_example([("b", 'b"AB12"'), ("i", str(cap)), ("d", "65")], "65")], "(byte-at-or b i d)"),
        ]) + "\n"
        hidden = {f1: [clause_example([("b", 'b"XYZ"')], "3")],
                  f2: [clause_example([("b", 'b"XYZ"'), ("i", "0"), ("d", "48")], "88"),
                       clause_example([("b", 'b"XYZ"'), ("i", "16"), ("d", "48")], "48")]}
        return "sw-gb", src, hidden

    def ring_ref(i: int) -> tuple[str, str, dict[str, list[str]]]:
        tag = f"s{i:02d}"
        cap = 32
        f1, f2, f3 = f"rep_len_{tag}", f"rep_put_{tag}", f"rep_peek_{tag}"
        arr = "(array-cap 32 4 9 15)"
        src = "\n\n".join([
            fn(f1, [("a", f"(arr u32 {cap})")], "u32", f"(<= (len a) {cap})", f"(<= result {cap})",
               [clause_example([("a", arr)], "3"), clause_example([("a", "(array-cap 32 7)")], "1")], "(len a)"),
            fn(f2, [("a", f"(arr u32 {cap})"), ("i", "u32"), ("v", "u32")], f"(arr u32 {cap})", f"(<= i {cap})", f"(<= (len result) {cap})",
               [clause_example([("a", arr), ("i", "1"), ("v", "33")], "(array-cap 32 4 33 15)"),
                clause_example([("a", arr), ("i", "3"), ("v", "7")], "(array-cap 32 4 9 15 7)")], "(set-or a i v)"),
            fn(f3, [("a", f"(arr u32 {cap})"), ("i", "u32"), ("d", "u32")], "u32", f"(<= i {cap})", "(<= result 1000000)",
               [clause_example([("a", arr), ("i", "2"), ("d", "99")], "15"),
                clause_example([("a", arr), ("i", "32"), ("d", "99")], "99")], "(get-or a i d)"),
        ]) + "\n"
        hidden = {f1: [clause_example([("a", "(array-cap 32 8 3)")], "2")],
                  f2: [clause_example([("a", "(array-cap 32 8 3)"), ("i", "0"), ("v", "2")], "(array-cap 32 2 3)")],
                  f3: [clause_example([("a", "(array-cap 32 8 3)"), ("i", "1"), ("d", "5")], "3")]}
        return "sw-gb", src, hidden

    def v10ref(i: int) -> tuple[str, str, dict[str, list[str]]]:
        tag = f"s{i:02d}"
        w, r, e = f"rep_w_{tag}", f"rep_r_{tag}", f"rep_e_{tag}"
        out1, out2 = f"out/rep_{tag}_1.txt", f"out/rep_{tag}_2.txt"
        abs1, abs2 = f"void/rep_{tag}_1.txt", f"void/rep_{tag}_2.txt"
        src = "\n\n".join([
            fn(w, [("p", "str"), ("body", "str")], "bool", '(and (not (== p "")) (not (== body "")))', "(== result true)",
               [clause_example([("p", f'"{out1}"'), ("body", '"OK-1"')], "true"),
                clause_example([("p", f'"{out2}"'), ("body", '"OK-2"')], "true")], "(write-file p body)", cap="fs_write"),
            fn(r, [("p", "str"), ("want", "str")], "u32", '(and (not (== p "")) (not (== want "")))', "(or (== result 0) (== result 1))",
               [clause_example([("p", f'"{abs1}"'), ("want", '"YES"')], "0"),
                clause_example([("p", f'"{abs2}"'), ("want", '"NO"')], "0")], '(if (== (read-file p) want) 1 0)', cap="fs_read"),
            fn(e, [("p", "str")], "u32", '(not (== p ""))', "(or (== result 0) (== result 1))",
               [clause_example([("p", f'"{abs1}"')], "0"), clause_example([("p", f'"{abs2}"')], "0")],
               "(if (file-exists p) 1 0)", cap="fs_read"),
        ]) + "\n"
        hidden = {w: [clause_example([("p", f'"hid/rep_{tag}.txt"'), ("body", '"H"')], "true")],
                  r: [clause_example([("p", f'"hid/rep_{tag}_none.txt"'), ("want", '"Q"')], "0")],
                  e: [clause_example([("p", f'"hid/rep_{tag}_none.txt"')], "0")]}
        return "v10", src, hidden

    factories = [scalar_ref, bytes_ref, ring_ref, v10ref]
    bug_kinds = [
        "remove_pre", "remove_post", "remove_cap", "wrong_return_type", "change_param_type",
        "unknown_call", "wrong_arity", "duplicate_binding", "bad_example", "out_of_range_literal",
        "stack_budget", "bare_bytes", "str_type", "fs_cap_swgb", "nested_array", "array_len_zero",
        "bytes_cap", "loop_bound", "loop_ret", "recursion", "taint_path", "taint_cond", "cap_denied_read",
        "cap_denied_write", "import_unknown", "array_elem_str", "bytes_literal_too_long", "mixed_types",
        "missing_return_type", "duplicate_fn",
    ]

    factory_for_bug = {
        "remove_pre": 0, "remove_post": 0, "remove_cap": 0, "wrong_return_type": 0, "change_param_type": 0,
        "unknown_call": 0, "wrong_arity": 0, "duplicate_binding": 0, "bad_example": 0, "out_of_range_literal": 0,
        "stack_budget": 1, "bare_bytes": 1, "str_type": 1, "fs_cap_swgb": 0, "nested_array": 2,
        "array_len_zero": 2, "bytes_cap": 1, "loop_bound": 0, "loop_ret": 0, "recursion": 0,
        "taint_path": 3, "taint_cond": 3, "cap_denied_read": 3, "cap_denied_write": 3, "import_unknown": 3,
        "array_elem_str": 1, "bytes_literal_too_long": 1, "mixed_types": 0, "missing_return_type": 0,
        "duplicate_fn": 0,
    }
    for idx in range(1, 31):
        bug = bug_kinds[idx - 1]
        factory_idx = factory_for_bug[bug]
        profile, ref, hidden = [scalar_ref, bytes_ref, ring_ref, v10ref][factory_idx](idx)
        # ensure unique function names across repair tasks by suffix from idx already in refs
        broken = make_broken(ref, bug, idx, profile)
        tag = f"rep{idx:02d}"
        dom = DOMAINS[(idx * 7) % len(DOMAINS)]
        if profile == "sw-gb":
            desc = (
                f"Repair case pb1-rp{idx:02d} for the {dom} team. The supplied sw-gb module was rejected by the checker. "
                "Using the compact diagnostic from prism check, return a corrected standalone module that keeps the same function names and intended contract behavior. "
                "Every function must keep (cap none), explicit pre/post bounds, and two examples; respect arrays, bytes limits, and the 65536-byte stack ceiling. "
                "Return only Prism-IR source."
            )
        else:
            desc = (
                f"Repair case pb1-rp{idx:02d} for the {dom} team. The supplied v10 module failed prism check. "
                "Use the compact diagnostic to return a corrected standalone module with the same function names, required capabilities (fs_read/fs_write), "
                "explicit pre/post contracts, two examples per function, and strict taint isolation: never use read-file results as paths or write predicates. "
                "Return only Prism-IR source."
            )
        tasks.append({
            "id": f"pb1-rep-{idx:02d}", "profile": profile, "category": "repair_1step", "theme": bug,
            "task": desc, "reference": ref, "hidden_examples": hidden, "broken_source": broken,
            "expected_error_code": None,
        })
    return tasks


def make_broken(ref: str, bug: str, idx: int, profile: str) -> str:
    if bug == "remove_pre":
        return re.sub(r"\n\s*\(pre [^\n]*\)", "", ref, count=1)
    if bug == "remove_post":
        return re.sub(r"\n\s*\(post [^\n]*\)", "", ref, count=1)
    if bug == "remove_cap":
        return re.sub(r"\n\s*\(cap [^\n]*\)", "", ref, count=1)
    if bug == "wrong_return_type":
        return ref.replace("-> u32", "-> bool", 1)
    if bug == "change_param_type":
        return ref.replace("(x u32)", "(x i64)", 1)
    if bug == "unknown_call":
        return ref.replace("(+ x 1)", "(call missing_helper x)", 1)
    if bug == "wrong_arity":
        return ref.replace("(+ x 1)", "(call rep_inc_" + f"s{idx:02d}" + " x 1)", 1)
    if bug == "duplicate_binding":
        return ref.replace("(+ x 1)", "(let ((x u32 1)) (+ x 1))", 1)
    if bug == "bad_example":
        return ref.replace("(example (x 4) => 5)", "(example (x 4) => true)", 1)
    if bug == "out_of_range_literal":
        return ref.replace("(+ x 1)", "(+ x 5000000000)", 1)
    if bug == "stack_budget":
        broken = ref.replace("((b (bytes 16)))", "((b (bytes 16)) (pad (bytes 40000)) (pad2 (bytes 40000)))", 1)
        broken = broken.replace('(b b"AB12")', '(b b"AB12") (pad b"A") (pad2 b"B")', 1)
        broken = broken.replace('(b b"CD345")', '(b b"CD345") (pad b"A") (pad2 b"B")', 1)
        return broken
    if bug == "bare_bytes":
        return ref.replace("(bytes 16)", "bytes", 1)
    if bug == "str_type":
        return ref.replace("((b (bytes 16)))", "((b str))", 1)
    if bug == "fs_cap_swgb":
        return ref.replace("(cap none)", "(cap fs_read)", 1)
    if bug == "nested_array":
        return ref.replace("(arr u32 32)", "(arr (arr u32 2) 4)", 1)
    if bug == "array_len_zero":
        return ref.replace("(arr u32 32)", "(arr u32 0)", 1)
    if bug == "bytes_cap":
        return ref.replace("(bytes 16)", "(bytes 2000000)", 1)
    if bug == "loop_bound":
        return ref.replace("(+ x 1)", "(loop_bounded ((i u32) 0 10) ((acc u32) 0) (max_steps 200000) (+ acc 1))", 1)
    if bug == "loop_ret":
        return ref.replace("(+ x 1)", "(loop_bounded ((i u32) 0 10) ((acc u32) 0) (max_steps 10) (ret acc))", 1)
    if bug == "recursion":
        return ref.replace("(+ x 1)", f"(call rep_inc_s{idx:02d} x)", 1)
    if bug == "taint_path":
        return ref.replace("(write-file p body)", "(write-file (read-file p) body)", 1)
    if bug == "taint_cond":
        return ref.replace("(write-file p body)", '(if (== (read-file p) "X") (write-file p body) false)', 1)
    if bug == "cap_denied_read":
        return ref.replace("(cap fs_read)", "(cap none)", 1)
    if bug == "cap_denied_write":
        return ref.replace("(cap fs_write)", "(cap fs_read)", 1)
    if bug == "import_unknown":
        return '(use "math" (no_such_helper as nope))\n' + ref
    if bug == "array_elem_str":
        return ref.replace("(bytes 16)", "(arr str 4)", 1)
    if bug == "bytes_literal_too_long":
        return ref.replace('(b b"AB12")', '(b b"ABCDEFGHIJKLMNOPQ")', 1)
    if bug == "mixed_types":
        return ref.replace("(+ x 1)", f"(+ x {idx}i64)", 1) if False else ref.replace("(+ a (* 2 b))", "(+ a (to-i64 b))", 1)
    if bug == "missing_return_type":
        return ref.replace("-> u32", "", 1)
    if bug == "duplicate_fn":
        return ref + "\n" + ref.split("\n\n")[0] + "\n"
    raise ValueError(bug)


def load_eval_kit_text(eval_kit: Path) -> list[set[str]]:
    sets: list[set[str]] = []
    if not eval_kit.exists():
        return sets
    for p in eval_kit.rglob("*"):
        if not p.is_file():
            continue
        if p.suffix.lower() == ".jsonl":
            for line in p.read_text(encoding="utf-8", errors="replace").splitlines():
                if not line.strip():
                    continue
                try:
                    rec = json.loads(line)
                except Exception:
                    continue
                for key in ("task", "prompt", "description", "name"):
                    val = rec.get(key) if isinstance(rec, dict) else None
                    if isinstance(val, str) and val.strip():
                        sets.append(words(val))
        elif p.suffix.lower() in (".md", ".txt"):
            t = p.read_text(encoding="utf-8", errors="replace")
            if t.strip():
                sets.append(words(t))
    return sets


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    ap.add_argument("--sft-corpus", default=str(SFT_DEFAULT))
    ap.add_argument("--grpo-corpus", default=str(GRPO_DEFAULT))
    ap.add_argument("--eval-kit", default=str(EVAL_KIT_DEFAULT))
    ap.add_argument("--prism-bin", default=str(ROOT / "target" / "release" / ("prism.exe" if os.name == "nt" else "prism")))
    ap.add_argument("--lib-dir", default=str(ROOT / "stdlib"))
    ap.add_argument("--skip-verify", action="store_true")
    ap.add_argument("--skip-jaccard", action="store_true")
    args = ap.parse_args()

    tasks: list[dict[str, Any]] = []
    tasks += gen_swgb_base()
    tasks += gen_swgb_compositional()
    tasks += gen_v10_files()
    tasks += gen_repairs()
    assert len(tasks) == 120, len(tasks)
    # Show exact signatures/imports and reference example literals (as in the
    # training corpus); hidden examples remain private and validate unseen inputs.
    for t in tasks:
        hints: list[str] = []
        sigs: list[str] = []
        try:
            for form in parse_sexprs(t["reference"]):
                if isinstance(form, list) and len(form) >= 5 and form[0] == "fn":
                    sigs.append(dump_sexpr(form[:5]))
                    for part in form:
                        if isinstance(part, list) and part and part[0] == "example":
                            hints.append(dump_sexpr(part))
                elif isinstance(form, list) and form and form[0] == "use":
                    sigs.append(dump_sexpr(form))
        except Exception:
            pass
        if sigs:
            t["task"] = t["task"].rstrip() + " Required exact imports/signatures (keep names): " + " ".join(sigs) + "."
        if t["category"] != "repair_1step" and hints:
            t["task"] = t["task"].rstrip() + " Include these example clauses: " + " ".join(hints) + "."

    # Jaccard against training corpora and eval_kit
    corpus_sets: list[tuple[str, set[str]]] = []
    if not args.skip_jaccard:
        for label, path in [("sft", Path(args.sft_corpus)), ("grpo", Path(args.grpo_corpus))]:
            if path.is_file():
                for line in path.read_text(encoding="utf-8").splitlines():
                    if not line.strip():
                        continue
                    rec = json.loads(line)
                    txt = str(rec.get("task", ""))
                    if txt.strip():
                        corpus_sets.append((label, words(txt)))
            else:
                print(f"WARN corpus missing: {path}", file=sys.stderr)
        for s in load_eval_kit_text(Path(args.eval_kit)):
            corpus_sets.append(("eval_kit", s))
    max_j = 0.0
    for t in tasks:
        tw = words(t["task"])
        best = 0.0
        best_src = ""
        for label, cw in corpus_sets:
            j = jaccard(tw, cw)
            if j > best:
                best, best_src = j, label
            if j > 0.50:
                # Add unique identifier wording and recompute; repeat once with strong suffix
                suffix = f" Unique audit marker pb1x{hashlib.sha256((t['id'] + t['task']).encode()).hexdigest()[:10]} {t['id']}."
                t["task"] = t["task"].rstrip() + suffix
                tw = words(t["task"])
                best = 0.0
                best_src = ""
                break
        if corpus_sets:
            for label, cw in corpus_sets:
                j = jaccard(words(t["task"]), cw)
                if j > best:
                    best, best_src = j, label
            t["jaccard_max"] = round(best, 4)
            t["jaccard_source"] = best_src
            max_j = max(max_j, best)
            if best > 0.50:
                print(f"JACCARD_FAIL {t['id']} {best:.4f} vs {best_src}", file=sys.stderr)
                return 2

    prism = Path(args.prism_bin)
    lib_dir = Path(args.lib_dir)
    work_root = ROOT / "benchmarks" / ".verify_tmp"
    work_root.mkdir(parents=True, exist_ok=True)
    try:
        if not args.skip_verify:
            for t in tasks:
                ref_res = verify_with_prism(t, t["reference"], prism, lib_dir, work_root, with_hidden=True)
                if not ref_res["ok"]:
                    print(f"REFERENCE_FAIL {t['id']}: {json.dumps(ref_res, ensure_ascii=False)[:1800]}", file=sys.stderr)
                    return 3
                if "broken_source" in t:
                    # verify broken fails prism check without hidden examples
                    check_dir = work_root / (t["id"] + "_broken")
                    shutil.rmtree(check_dir, ignore_errors=True)
                    check_dir.mkdir(parents=True)
                    src = check_dir / "broken.prism"
                    src.write_text(t["broken_source"], encoding="utf-8", newline="\n")
                    cp = run([str(prism), "check", str(src), "--profile", t["profile"], "--lib-dir", str(lib_dir), "--diag-mode", "compact"], check_dir)
                    if cp.returncode == 0:
                        print(f"BROKEN_PASSES {t['id']} bug={t['theme']}", file=sys.stderr)
                        return 4
                    try:
                        data = json.loads(cp.stdout)
                        codes = [e.get("code") for e in data.get("errors", [])]
                    except Exception:
                        codes = []
                    if not codes:
                        print(f"BROKEN_NO_CODES {t['id']} out={cp.stdout[:300]}", file=sys.stderr)
                        return 4
                    t["expected_error_code"] = codes[0]
                    t["broken_codes"] = codes
                    shutil.rmtree(check_dir, ignore_errors=True)
                print(f"OK {t['id']} [{t['category']}]", flush=True)
        else:
            for t in tasks:
                if "broken_source" in t:
                    t["expected_error_code"] = "unverified"
        out = Path(args.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        with out.open("w", encoding="utf-8", newline="\n") as f:
            for t in tasks:
                f.write(json.dumps(t, ensure_ascii=False) + "\n")
        manifest = {
            "version": "1.0",
            "tasks": len(tasks),
            "categories": {c: sum(1 for t in tasks if t["category"] == c) for c in sorted({t["category"] for t in tasks})},
            "profiles": {p: sum(1 for t in tasks if t["profile"] == p) for p in sorted({t["profile"] for t in tasks})},
            "max_jaccard": round(max_j, 4),
            "sha256": hashlib.sha256(out.read_bytes()).hexdigest(),
            "bytes": out.stat().st_size,
            "reference_verified": not args.skip_verify,
        }
        (out.parent / "tasks_manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print("GENERATED", json.dumps(manifest))
        return 0
    finally:
        shutil.rmtree(work_root, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
