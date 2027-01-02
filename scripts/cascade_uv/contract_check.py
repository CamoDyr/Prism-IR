"""Local contract-check for SFT + Hybrid-Thinking + GRPO + GGUF dry-run (no torch/trl)."""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any

from . import corpus, export_plan, rewards, sft_format, thinking, tool_schema

PASS_MARK = "[contract-check] PASS"


def _find_file(cands: list[Path]) -> Path | None:
    for p in cands:
        if p.is_file():
            return p
    return None


def _find_prism(repo: Path, explicit: str | None = None) -> Path | None:
    cands = []
    if explicit:
        cands.append(Path(explicit))
    cands += [
        repo / "target" / "release" / "prism.exe",
        repo / "target" / "release" / "prism",
        repo.parent / "prism_outsource_sandbox" / "bin" / "prism.exe",
    ]
    return _find_file(cands)


def _find_prism_mcp(repo: Path) -> Path | None:
    return _find_file([
        repo / "target" / "release" / "prism-mcp.exe",
        repo / "target" / "release" / "prism-mcp",
        repo.parent / "prism_outsource_sandbox" / "bin" / "prism-mcp.exe",
    ])


def _live_mcp_tools(prism_mcp: Path) -> dict[str, dict[str, Any]]:
    sandbox = Path(tempfile.mkdtemp(prefix="contract_mcp_"))
    try:
        (sandbox / "stdlib").mkdir(parents=True, exist_ok=True)
        proc = subprocess.Popen(
            [str(prism_mcp), "--sandbox", str(sandbox), "--lib-dir", "stdlib"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, encoding="utf-8", errors="replace",
        )
        msgs = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "contract-check", "version": "1.0"}}},
            {"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        ]
        out, err = proc.communicate("\n".join(json.dumps(m) for m in msgs) + "\n", timeout=30)
        del err
        for line in out.splitlines():
            try:
                obj = json.loads(line)
            except Exception:  # noqa: BLE001
                continue
            if obj.get("id") == 2:
                return {t["name"]: t.get("inputSchema", {}) for t in obj["result"]["tools"]}
        raise RuntimeError("no tools/list response from prism-mcp")
    finally:
        shutil.rmtree(sandbox, ignore_errors=True)


from .contract_fakes import FakeTokenizer


def _check(cond: bool, name: str, detail: str, failures: list[str], lines: list[str]) -> None:
    if cond:
        lines.append(f"{PASS_MARK} {name}: {detail}")
    else:
        failures.append(f"{name}: {detail}")
        lines.append(f"[contract-check] FAIL {name}: {detail}")


def run_contract_check(args: Any) -> int:
    failures: list[str] = []
    lines: list[str] = []
    repo = Path(__file__).resolve().parent.parent.parent
    corpus_path = corpus.resolve_input_file(
        corpus.SFT_FILENAME, explicit=getattr(args, "corpus", None),
        repo_root_path=repo, env_var="PRISM_CORPUS", allow_download=False,
    )
    records, stats = corpus.validate_corpus(
        corpus_path,
        expected_sha256=getattr(args, "corpus_sha256", corpus.EXPECTED_CORPUS_SHA256),
        tasks_path=getattr(args, "tasks", None),
        max_jaccard=float(getattr(args, "dedup_max_jaccard", 0.45)),
        limit=None, repo_root_path=repo,
    )
    _check(stats["sha256"] == corpus.EXPECTED_CORPUS_SHA256, "corpus.sha256", stats["sha256"], failures, lines)
    _check(stats["records"] == 5325 and stats["records_raw"] == 5325, "corpus.rows", f"{stats['records']}/5325", failures, lines)
    _check(stats["records_dropped_dedup"] == 0 and stats["max_jaccard"] <= 0.45,
           "corpus.dedup", f"max_jaccard={stats['max_jaccard']} dropped={stats['records_dropped_dedup']}", failures, lines)
    _check(stats["think_mode_raw"].get("on") == 1675 and stats["think_mode_raw"].get("off") == 150
           and stats["think_mode_raw"].get("missing") == 3500, "corpus.think_modes",
           str(stats["think_mode_raw"]), failures, lines)
    _check(stats["tool_steps"].get("prism_shell_step") == 700 and stats["tool_steps"].get("prism_run") == 300
           and stats["tool_records"] == 300, "corpus.tool_steps", str(stats["tool_steps"]), failures, lines)
    lines.append(f"[contract-check] corpus stats: records={stats['records']} profiles={stats['profiles']} "
                 f"think_norm={stats['think_mode_normalized']} categories={len(stats['categories'])}")

    # MCP tool schema compatibility (live prism-mcp tools/list).
    prism_mcp = _find_prism_mcp(repo)
    if prism_mcp:
        try:
            live = _live_mcp_tools(prism_mcp)
            for name in tool_schema.ALLOWED_TOOLS:
                schema = tool_schema.TOOL_SCHEMAS[name]
                ls = live.get(name, {})
                ok = (set(ls.get("required", [])) == set(schema["required"])
                      and set(schema["properties"]).issubset(set((ls.get("properties") or {}).keys())))
                _check(ok, f"mcp.schema.{name}", f"live_required={ls.get('required')}", failures, lines)
        except Exception as exc:  # noqa: BLE001
            _check(False, "mcp.schema.live", f"{type(exc).__name__}: {exc}", failures, lines)
    else:
        _check(False, "mcp.schema.live", "prism-mcp binary not found", failures, lines)

    # GRPO pool contract.
    pool_combined = corpus.build_grpo_pool(records, source="combined", grpo_file=getattr(args, "grpo_file", None), repo_root_path=repo)
    pool_600 = corpus.build_grpo_pool(records, source="grpo600", grpo_file=getattr(args, "grpo_file", None), repo_root_path=repo)
    pool_5325 = corpus.build_grpo_pool(records, source="corpus5325", repo_root_path=repo)
    _check(len(pool_600) == 600 and len(pool_5325) == 5325 and len(pool_combined) >= 1975,
           "grpo.pools", f"combined={len(pool_combined)} grpo600={len(pool_600)} corpus5325={len(pool_5325)}",
           failures, lines)
    lines.append(f"[contract-check] grpo combined={len(pool_combined)} profiles="
                 f"{sorted(set(p['profile'] for p in pool_combined))}")

    # Hybrid-Thinking formatting + tool trajectories on fake tokenizers.
    on_rec = next(r for r in records if r.get("think_mode") == "on" and not r.get("steps"))
    off_rec = next(r for r in records if r.get("think_mode") == "off" and not r.get("steps"))
    legacy_rec = next(r for r in records if r.get("think_mode") is None and r.get("category") == "sw-gb")
    mcp_recs = [r for r in records if r.get("steps")]
    parsed_on = thinking.parse_record_think(on_rec)
    parsed_off = thinking.parse_record_think(off_rec)
    parsed_legacy = thinking.parse_record_think(legacy_rec)
    _check(parsed_legacy["mode"] == "off" and parsed_legacy["thinking"] == "", "thinking.legacy",
           parsed_legacy["mode"], failures, lines)
    fake = FakeTokenizer(tools=True, reasoning=True)
    fake_no_tools = FakeTokenizer(tools=False, reasoning=False)
    for label, rec, mode in (("on", on_rec, "on"), ("off", off_rec, "off"), ("legacy", legacy_rec, "off")):
        msgs, tools = sft_format.record_messages(rec, "sys")
        text = sft_format.render_with_mode(fake, msgs, tools, native=True)
        ok_text = thinking.THINK_CLOSE in text and (mode == "on") == bool(thinking.parse_record_think(rec)["thinking"])
        ex = sft_format.tokenize_messages_example(fake, msgs, tools=tools, max_length=4096)
        trainable = sum(1 for x in ex["labels"] if x != -100)
        _check(ok_text and trainable > 0, f"thinking.render.{label}", f"think={mode} trainable={trainable}",
               failures, lines)
    # all 300 mcp records canonicalize; native + fallback tokenization.
    step_total = 0
    for rec in mcp_recs:
        step_total += len(tool_schema.canonicalize_steps(rec))
    _check(step_total == 1000 and len(mcp_recs) == 300, "tools.mcp_steps", f"{step_total} steps / {len(mcp_recs)} records", failures, lines)
    msgs, tools = sft_format.record_messages(mcp_recs[0], "sys")
    native_text = sft_format.render_with_mode(fake, msgs, tools, native=True)
    fallback_text = sft_format.render_with_mode(fake_no_tools, msgs, tools, native=False)
    ex_native = sft_format.tokenize_messages_example(fake, msgs, tools=tools, max_length=4096)
    ex_fallback = sft_format.tokenize_messages_example(fake_no_tools, msgs, tools=tools, max_length=4096)
    _check("prism_shell_step" in native_text and "tool_response" in native_text
           and "prism_shell_step" in fallback_text and "<tool_calls>" in fallback_text
           and sum(1 for x in ex_native["labels"] if x != -100) > 0
           and sum(1 for x in ex_fallback["labels"] if x != -100) > 0,
           "tools.trajectory_render", f"native={len(ex_native['input_ids'])} fallback={len(ex_fallback['input_ids'])}",
           failures, lines)
    # Nanbeige chat template expands tool_call.arguments only when it is a mapping.
    fake_mapping = FakeTokenizer(tools=True, reasoning=True)
    fake_mapping.chat_template = "Fake ChatML reasoning_content tool_call.arguments is mapping"
    prepared_mcp = sft_format._prepare_native_messages(fake_mapping, msgs)
    mapping_args_ok = any(
        isinstance(tc.get("function", {}).get("arguments"), dict)
        for msg in prepared_mcp
        if msg.get("role") == "assistant"
        for tc in (msg.get("tool_calls") or [])
        if isinstance(tc, dict)
    )
    _check(mapping_args_ok, "tools.native_mapping_args", "tool_call.arguments converted to mapping for XML template",
           failures, lines)

    # GRPO compiler reward dry-run with real prism 1.0.0 + rustc.
    prism = _find_prism(repo, getattr(args, "prism_bin", None))
    stdlib = Path(getattr(args, "lib_dir", str(repo / "stdlib")))
    rustc = rewards.find_rustc()
    if not prism:
        _check(False, "reward.prism", "prism binary not found", failures, lines)
    else:
        ver = subprocess.run([str(prism), "--version"], capture_output=True, text=True, timeout=10)
        _check("1.0.0" in (ver.stdout + ver.stderr), "reward.prism_version", (ver.stdout or ver.stderr).strip(), failures, lines)

    def find_valid_code(profile: str) -> str:
        for rec in records:
            if rec.get("profile") != profile or rec.get("steps"):
                continue
            code = thinking.record_answer_code(rec)
            res = rewards.run_prism_pipeline(code, profile, prism, stdlib, rustc=rustc, run_tests=True)
            if res.get("tests_run"):
                return code
        return ""

    if prism and rustc and stdlib.is_dir():
        for profile in ("sw-gb", "v10"):
            code = find_valid_code(profile)
            if not code:
                _check(False, f"reward.sample.{profile}", "no compiling corpus code", failures, lines)
                continue
            good = f"{thinking.THINK_OPEN}\nPlan {profile} carefully.\n{thinking.THINK_CLOSE}\n{code}"
            res_good = rewards.score_completion(good, profile, prism, stdlib, rustc=rustc)
            _check(res_good["reward"] == 1.0 and not res_good["penalties"], f"reward.good.{profile}",
                   f"reward={res_good['reward']} err={res_good['pipeline'].get('error')}", failures, lines)
            bad_think = f"{thinking.THINK_OPEN}\nunclosed plan\n{code}"
            res_bad = rewards.score_completion(bad_think, profile, prism, stdlib, rustc=rustc)
            _check(res_bad["malformed_think"] and res_bad["reward"] < 1.0, f"reward.think_penalty.{profile}",
                   f"reward={res_bad['reward']}", failures, lines)
            # Prefilled think token in Nanbeige prompt: completion only closes the think block.
            prefilled = f"Plan {profile}.\n{thinking.THINK_CLOSE}\n{code}"
            res_prefill = rewards.score_completion(prefilled, profile, prism, stdlib, rustc=rustc)
            _check(not res_prefill["malformed_think"] and res_prefill["reward"] == 1.0,
                   f"reward.prefilled_think.{profile}",
                   f"reward={res_prefill['reward']} malformed={res_prefill['malformed_think']}", failures, lines)
        code_sw = find_valid_code("sw-gb")
        looped = code_sw + "\n" * 12
        res_loop = rewards.score_completion(looped, "sw-gb", prism, stdlib, rustc=rustc)
        _check(res_loop["loop"] and res_loop["penalties"].get("loop", 0) < 0, "reward.loop_penalty",
               f"reward={res_loop['reward']}", failures, lines)
        bad_tool = code_sw + '\n<tool_calls>[{"name":"prism_run","arguments":{"bad":1}}]</tool_calls>'
        res_tool = rewards.score_completion(bad_tool, "sw-gb", prism, stdlib, rustc=rustc)
        _check((not res_tool["tool_calls_ok"]) and res_tool["penalties"].get("tool_calls", 0) < 0,
               "reward.tool_penalty", res_tool["tool_calls_reason"], failures, lines)
        xml_good = code_sw + (
            "\n<tool_call>\n<function=prism_shell_step>\n<parameter=step>\n"
            "(step (file-exists \"x\"))\n</parameter>\n</function>\n</tool_call>"
        )
        xml_bad = code_sw + (
            "\n<tool_call>\n<function=prism_shell_step>\n<parameter=bad>\n"
            "x\n</parameter>\n</function>\n</tool_call>"
        )
        ok_good, err_good = rewards.validate_completion_tool_calls(xml_good)
        ok_bad, err_bad = rewards.validate_completion_tool_calls(xml_bad)
        _check(ok_good and not ok_bad, "reward.tool_xml",
               f"valid_xml={ok_good} bad_xml_reason={err_bad or err_good}", failures, lines)
        fn = rewards.make_reward_function(prism, stdlib, rustc=rustc)
        code_v10 = find_valid_code("v10")
        rewards_out = fn(
            [f"{thinking.THINK_OPEN}\ncheck\n{thinking.THINK_CLOSE}\n{code_sw}",
             f"{thinking.THINK_OPEN}\ncheck\n{thinking.THINK_CLOSE}\n{code_v10}"],
            profile=["sw-gb", "v10"],
        )
        _check(rewards_out == [1.0, 1.0], "reward.batch", str(rewards_out), failures, lines)
    else:
        _check(False, "reward.toolchain", f"prism={prism} rustc={rustc} stdlib={stdlib}", failures, lines)

    # GRPO sampling defaults (4B / 33B) + overrides.
    samp_s = export_plan.resolve_grpo_sampling("student")
    samp_t = export_plan.resolve_grpo_sampling("teacher")
    samp_ov = export_plan.resolve_grpo_sampling("student", temperature=0.1, top_p=0.2, top_k=3)
    _check(samp_s["temperature"] == 0.6 and samp_s["top_p"] == 0.95 and samp_s["top_k"] == 20
           and samp_t["temperature"] == 0.7 and samp_t["top_p"] == 0.9 and samp_t["top_k"] == 20
           and samp_ov["temperature"] == 0.1 and samp_ov["top_k"] == 3,
           "grpo.sampling_defaults", f"student={samp_s} teacher={samp_t}", failures, lines)

    # Export / GGUF / MANIFEST dry-run plan.
    plan_s = export_plan.export_plan("student", stats, 500)
    plan_t = export_plan.export_plan("teacher", stats, 500)
    _check(plan_s["quant_types"] == ["Q8_0", "Q6_K", "Q4_K_M", "IQ4_XS"]
           and plan_t["quant_types"] == ["Q6_K", "Q4_K_M", "IQ4_XS"]
           and plan_s["hf_repo_id"] == "CamoDyr/spectrum-uv-a-swgb-3b-v1"
           and plan_t["hf_repo_id"] == "CamoDyr/spectrum-uv-swgb-wou-32b-v1",
           "export.plan", f"student={plan_s['quant_types']} teacher={plan_t['quant_types']}", failures, lines)
    selected = export_plan.imatrix_candidates(records, max_examples=500)
    _check(len(selected) == 500 and {r["profile"] for r in selected} == {"sw-gb", "v10"},
           "export.imatrix", f"selected={len(selected)} profiles={sorted({r['profile'] for r in selected})}",
           failures, lines)
    _check("sha256" in export_plan.plan_manifest_schema("student")["artifacts"][0], "export.manifest_schema",
           "MANIFEST.json artifacts include sha256", failures, lines)

    # Cloud template contract (3 files only, no secrets/IPs).
    cloud_dir = repo / "training" / "cloud"
    env_ex = cloud_dir / ".env.example"
    runner = cloud_dir / "run_train_5325.sh"
    runbook = cloud_dir / "CLOUD_RUNBOOK.md"
    files_ok = env_ex.is_file() and runner.is_file() and runbook.is_file()
    _check(files_ok, "cloud.files", f"exists={files_ok}", failures, lines)
    if files_ok:
        runbook_text = runbook.read_text(encoding="utf-8")
        all_text = env_ex.read_text(encoding="utf-8") + "\n" + runner.read_text(encoding="utf-8") + "\n" + runbook_text
        secrets_ok = not re.search(r"hf_[A-Za-z0-9]{20,}", all_text) and not re.search(r"\b(?:\d{1,3}\.){3}\d{1,3}\b", all_text)
        _check(secrets_ok, "cloud.no_secrets_or_ips", "no real tokens/IPs found", failures, lines)
        needed = ("/home/ubuntu/prism_cloud.env", "--rotate-env", "--stage", "student", "teacher", "both", "PRISM_ENV_ROTATED")
        _check(all(x in all_text for x in needed), "cloud.rotation_runbook",
               "rotate-env + stages + rotation reminder present", failures, lines)
        _check("20 GiB" in all_text and "78 GiB" in all_text and "Q8_0" in runbook_text and "IQ4_XS" in runbook_text
               and "Q6_K" in runbook_text, "cloud.gpu_estimates", "VRAM/quant guidance present", failures, lines)

    for line in lines:
        print(line)
    if failures:
        print(f"[contract-check] FAILED {len(failures)} check(s):", file=os.sys.stderr)
        for f in failures:
            print(" - " + f, file=os.sys.stderr)
        return 1
    print(f"{PASS_MARK} all checks passed ({len(lines)} PASS lines)")
    return 0
