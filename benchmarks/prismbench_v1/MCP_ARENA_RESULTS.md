# PrismBench v1.0 MCP Arena Results

- Generated: 2027-01-01T16:16:59Z
- prism-mcp.exe: 1.0.0 sha256 `8f654614ff9135786128cb017e8e3b6efe4a97b2cfefce377f7a0de7bd9e16a6`
- prism.exe: sha256 `41298e4842e1b0f60e4e362705216ad5a7aad46e4383f06748c031684c6010fe`
- Tasks: 40 (seed=42, limit=40); up to 4 tool-calling steps/task; temperature=0.0
- Tasks JSONL sha256: `c1790550ed65e9305e211e7603efe3c817314519bc749d74fea17fc6da5a9ee6`
- Task-data note: v1.0.0 strict example validation rejects duplicate examples; 31 hidden-example sets (30 v10 ex_* + pb1-comp-07 bump) were made distinct and all 120 references re-verified before this run.
- Latency = wall clock per task for model + prism-mcp interaction (excludes local hidden-test judge compilation/run); MCP latency is tool execution only.
- **Local baseline Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena):** run 2027-01-01T19:00:18Z (elapsed 3528 s + 479 s rerun); model `student-Q4_K_M.gguf` sha256 `e910b568e06d57f0047a1aa204de758bdf30923a36e2a264287d6c96970dfe81`; llama-server `1.1.1-dev` (build aa16847d7) on RTX 3050 Laptop 4GB, `-c 8192 -ngl 99 -fa on -ctk q8_0 -ctv q8_0`; temperature=0.6, top_p=0.95, top_k=20, disable_thinking=true; 4 v10 tasks rerun after runner context-overflow/malformed tool-call sanitization (all 4 still failed); merged trajectories keep 2 `bad tool args` model errors.
- Task ids: pb1-base-c10, pb1-base-c05, pb1-base-c01, pb1-base-r07, pb1-base-r03, pb1-base-b07, pb1-base-b06, pb1-base-c03, pb1-base-c02, pb1-base-c06, pb1-comp-15, pb1-comp-24, pb1-comp-16, pb1-comp-12, pb1-comp-17, pb1-comp-21, pb1-comp-18, pb1-comp-08, pb1-comp-27, pb1-comp-20, pb1-v10-14, pb1-v10-15, pb1-v10-25, pb1-v10-22, pb1-v10-01, pb1-v10-16, pb1-v10-09, pb1-v10-17, pb1-v10-28, pb1-v10-30, pb1-rep-29, pb1-rep-27, pb1-rep-01, pb1-rep-03, pb1-rep-14, pb1-rep-12, pb1-rep-17, pb1-rep-07, pb1-rep-19, pb1-rep-16

## Overall

| Model | Tasks | First-Turn Clean Pass@1 | MCP Loop Pass | Avg MCP calls/task | Avg steps | Avg latency (s) | Avg tokens (prompt+completion) |
|---|---:|---:|---:|---:|---:|---:|---:|
| positionapi/gpt-6.3-astra#high | 40 | 85.0% | 100.0% | 1.2 | 2.2 | 62.89 | 8594.5+674.6 |
| positionapi/claude-fable-5.2#high | 40 | 82.5% | 100.0% | 1.2 | 2.2 | 74.69 | 8532.8+648.9 |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) | 40 | 12.5% | 22.5% | 3.35 | 3.62 | 87.22 | 15886.7+1755.0 |

## Per category (MCP Arena)

| Model | Category | n | First-Turn Clean Pass@1 | MCP Loop Pass | Avg MCP calls | Avg latency (s) | Avg tokens |
|---|---|---:|---:|---:|---:|---:|---:|
| positionapi/gpt-6.3-astra#high | sw_gb_base | 10 | 90.0% | 100.0% | 1.1 | 82.71 | 8081.0 |
| positionapi/gpt-6.3-astra#high | sw_gb_compositional | 10 | 50.0% | 100.0% | 1.7 | 59.31 | 13016.7 |
| positionapi/gpt-6.3-astra#high | v10_files_taint | 10 | 100.0% | 100.0% | 1.0 | 52.96 | 8570.9 |
| positionapi/gpt-6.3-astra#high | repair_1step | 10 | 100.0% | 100.0% | 1.0 | 56.56 | 7407.9 |
| positionapi/claude-fable-5.2#high | sw_gb_base | 10 | 90.0% | 100.0% | 1.1 | 97.01 | 8108.4 |
| positionapi/claude-fable-5.2#high | sw_gb_compositional | 10 | 40.0% | 100.0% | 1.7 | 81.07 | 12622.8 |
| positionapi/claude-fable-5.2#high | v10_files_taint | 10 | 100.0% | 100.0% | 1.0 | 77.02 | 8591.7 |
| positionapi/claude-fable-5.2#high | repair_1step | 10 | 100.0% | 100.0% | 1.0 | 43.67 | 7403.7 |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) | sw_gb_base | 10 | 0.0% | 0.0% | 4.0 | 115.24 | 19539.8 |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) | sw_gb_compositional | 10 | 0.0% | 0.0% | 4.0 | 96.33 | 21027.3 |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) | v10_files_taint | 10 | 0.0% | 0.0% | 3.3 | 103.84 | 18827.9 |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) | repair_1step | 10 | 50.0% | 90.0% | 2.1 | 33.49 | 11172.0 |

## Comparison with single-shot PrismBench v1.0 (same category definitions)

Single-shot baselines are from `benchmarks/prismbench_v1/PrismBench_v1_results.json` (120 tasks: 30 per category; pre-R12 compiler); MCP Arena slice is 10 per category (40 total, seed=42). MCP `First-Turn Clean Pass@1` is analogous to single-shot Clean Pass@1; `MCP Loop Pass` includes up to 4 MCP tool steps (repair via prism-mcp) and is closest to Pass@1 + 1-Step Repair.

| Model / setting | sw_gb_base | sw_gb_compositional | v10_files_taint | repair_1step | Overall |
|---|---:|---:|---:|---:|---:|
| WoU 32B Q4_K_M (single-shot) (Clean / +Repair) | 50.0% / 56.67% | 0.0% / 3.33% | 66.67% / 80.0% | 93.33% / 93.33% | 52.5% / 58.33% |
| UV-A 3B/4B-class Q4_K_M (single-shot) (Clean / +Repair) | 6.67% / 10.0% | 0.0% / 0.0% | 0.0% / 0.0% | 70.0% / 70.0% | 19.17% / 20.0% |
| UV-A 3B/4B-class Q8_0 (single-shot) (Clean / +Repair) | 33.33% / 33.33% | 0.0% / 0.0% | 0.0% / 0.0% | 73.33% / 73.33% | 26.67% / 26.67% |
| positionapi/gpt-6.3-astra#high (MCP First-Turn) | 90.0% | 50.0% | 100.0% | 100.0% | 85.0% |
| positionapi/gpt-6.3-astra#high (MCP Loop) | 100.0% | 100.0% | 100.0% | 100.0% | 100.0% |
| positionapi/claude-fable-5.2#high (MCP First-Turn) | 90.0% | 40.0% | 100.0% | 100.0% | 82.5% |
| positionapi/claude-fable-5.2#high (MCP Loop) | 100.0% | 100.0% | 100.0% | 100.0% | 100.0% |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) (MCP First-Turn) | 0.0% | 0.0% | 0.0% | 50.0% | 12.5% |
| Spectrum UV-A 4B Q4_K_M (v1 pre-5325, MCP Arena) (MCP Loop) | 0.0% | 0.0% | 0.0% | 90.0% | 22.5% |

Full machine-readable per-task trajectories: `C:\Users\Arsen\Desktop\prism_outsource_sandbox\bench\mcp_arena_40_results.json`
Local baseline full trajectories: `C:\Users\Arsen\Desktop\prism_outsource_sandbox\bench\mcp_arena_40_uva4b_pre.json`

