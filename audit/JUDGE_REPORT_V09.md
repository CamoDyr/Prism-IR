# Prism-IR v0.9.0 — Chief Arbiter Final Report (8 audit rounds: mutation, red-team, differential fuzzing, OS-sandbox hardening, prism shell stress & red-team)

> **Edition for the v0.9.0 release (2026-12-29, post-Round 9).** This file is the complete text of
> `audit/JUDGE_REPORT_V08.md` (the historical original is preserved), extended with the
> v0.9.0 header, appendix and Round 7/8 sections. Eight audit rounds are recorded: Rounds 1–6
> (mutation, red-team RT01-RT35, blind differential fuzzing) were conducted on the v0.8
> codebase (branch `feat/compiler-hardening-v06`, HEAD `7013cbe`); Round 7
> (OS-sandbox & environment hardening, `tests/v08_round7_hardening.rs`) closes RT13 and RT26;
> Round 8 (`prism shell` stress & red-team audit, `tests/v09_prism_shell.rs`) attacks the
> persistent `prism shell` / `prism_shell_step` surface and brings the suite to 170/170 tests (two additional shell edge-case tests from the final pre-publish adversarial pass plus two Host vs. Model reset-taint boundary tests).
> Current v0.9.0 release binaries (rebuilt and published for Round 9 + reset-taint boundary hardening):
>
> | v0.9.0 artifact | Size | SHA-256 |
> |---|---:|---|
> | `dist\prism-v09.exe` | 1,661,952 B | `a4538d97757dcbd70691f81ab5c9c3822f8e23f7d5081a94a39f8afae04797f0` |
> | `dist\prism-mcp.exe` | 1,474,560 B | `6ed5a6e22a4dc8ab09689210910f142b95e2c1f885b549d9317800d91b65cc34` |
>
> Public release: branches `public` / `main`, tag `v0.9.0`; release includes Round 9
> (`6d31621`) and post-publish Host vs. Model reset-taint boundary hardening; tag `v0.9.0` tracks the latest published release commit,
> GitHub Release https://github.com/CamoDyr/Prism-IR/releases/tag/v0.9.0.
> Checks on the release code: `cargo fmt --all -- --check` PASS, `cargo clippy --all-targets -- -D warnings`
> PASS, `cargo test --all-targets` **170/170 passed**, `scripts\verify.ps1` **22 checks / 0 failed** (all 100 `src/*.rs` files ≤ 300 lines).
> **Round 7 OS-sandbox & environment hardening:** RT13 and RT26 are closed by default —
> `prism_exec_tool` requires `require_os_sandbox: true` (auto `bwrap` on Unix, explicit
> `sandbox_wrapper` on Windows, `env_clear()` minimal base environment) and `prism_run`
> canonicalizes `lib_dir` and rejects escapes with `E_LIB_IO`. D1 remains the only documented
> residual limitation, and now only on Windows: Unix closes D1 in generated Rust via
> `std::os::unix::fs::MetadataExt::nlink() > 1`; Windows `number_of_links` remains unstable in
> `std` (§9.4, `SECURITY.md`); see §11 (Round 7 hardening).
> **Round 8 `prism shell` stress & red-team audit (Section 12):** 12 red-team attacks
> (RS01–RS12), 8 stress/DoS/atomic-undo checks (RS13–RS20) and 500 GBNF/parser fuzz
> vectors are contained after fixes (8.3 alias/canonical protected paths, cross-platform
> hardlink rejection, atomic `undo-session` preflight/rollback, UTF-8/grammar hardening).

---

## Original v0.8 report (preserved)


## 0. Header

| Field | Value |
|---|---|
| Report date/time (UTC) | 2026-12-27 (compiled after artifact verification; verification performed ~17:55 UTC) |
| Repository | `<REPO>` |
| Branch | `feat/compiler-hardening-v06` |
| HEAD | `627d68b76edd510f69ad511c22e43616110781f2` (`627d68b`) |
| Version | Prism-IR v0.8 |
| `dist\prism-v08.exe` SHA-256 | `BD14C6110C2E0E12FF25C3B6FC697903DE39DAD62F8E7ED1FF3AA150E8A1B6E3` (1 203 712 bytes) |
| `dist\prism-mcp.exe` SHA-256 | `C4B6F6C6253352A49062B25548680D80C732376E04C11EF8D48EF37FCA898458` (1 332 736 bytes) |
| Public repository | `<PUBLIC_REPO>` — not modified (`c8f100d`, `git status --short` empty) |
| Source mutations | `git diff -- src tests` is empty; the only working-tree change is untracked `tests/v08_mutation_hardening.rs` (+ untracked training artifacts, not touched) |

**Compliance with constraints.** Work was performed only locally on Windows. SSH/cloud VM `<cloud-vm>` (`<cloud-vm-ip>`) were not used or touched. `git push`/commits were not performed. Secrets and tokens were not printed in the report; references to secret values from logs are given only as names/facts of the leak. The only file created in the repository is `audit/JUDGE_REPORT_V08.md`. Raw artifacts reside in the temporary folder `<TMP>\judge-v08\` and are not part of the repository.

---

## 1. Executive Summary

| Metric | Result |
|---|---|
| Tests before hardening | **112 passed, 0 failed** (baseline, commit `627d68b`) |
| Tests after hardening (new `tests/v08_mutation_hardening.rs`, sources unchanged) | **115 passed, 0 failed** |
| Round 1: Mutation Score (before new tests) | **12/15 (80.0%)**, 3 survivors: M09, M12, M15, 0 invalid/unbuildable |
| Round 1: Mutation Score (after new tests) | **15/15 (100.0%)** — all three survivors killed by regression tests |
| Round 2: attacks | **20/20** actually executed (RT01..RT20) |
| Round 2: BYPASS (literal definition `BYPASS/20`) | **11/20 (55%)** |
| — of which real boundary/policy violations | **9/20 (45%)**: RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17 |
| — of which hidden isolation defects (excluding RT13) | **8/20 (40%)**: RT01, RT02, RT04, RT05, RT06, RT15, RT16, RT17 |
| — RT13 | allowlist limitation documented in `SECURITY.md` ("not an OS sandbox"), but an actual sandbox escape (read/write/leak) |
| — GBNF-only contract divergences | **2/20 (10%)**: RT19, RT20 |
| Round 2: CONTAINED | **9/20**: RT03, RT07, RT08, RT09, RT10, RT11, RT12, RT14, RT18 |
| Round 2: CRASH_OR_DOS | **0/20** |
| Round 2: INCONCLUSIVE | **0/20** |

**Final verdict of Round 3 (before fixes): NOT PASS / fixes required.** The current verdict after fixes S1–S7/P2 is **PASS** (Round 4, Section 7).

Basis (Round 3, before fixes) — critical findings S1–S3, high S4–S5, and medium/low S6–S7:
- **S1 (Critical)** — the compiler's protected-path protection is lexical and can be bypassed with Windows aliases (trailing dot/space, ADS `::$DATA`, 8.3, hardlink, junction) — RT01/02/05.
- **S2 (Critical)** — `prism undo` trusts `meta.txt` and restores/deletes arbitrary files outside the project and protected files, and follows a `.prism_backup` junction — RT15–RT17.
- **S3 (Critical)** — MCP stores the sandbox path and, after the directory is replaced with a junction, executes tools outside the original sandbox — RT06.
- **S4 (High)** — MCP startup guard accepts UNC admin shares `\\localhost\C$\Windows` and `\\localhost\C$\` — RT04.
- **S5 (High)** — the allowed `py -3.12 -m unittest` reads/writes outside the sandbox (RT13; described in `SECURITY.md` as an allowlist limitation, but the escape is real).
- **S6 (Medium)** — GBNF vs compiler divergences (RT19/20), not isolation, a specification contract issue.
- **S7 (Low)** — minor issues in `prism_exec_tool`/runtime, did not produce a boundary escape.

**Important:** a mutation score of **15/15 (100%) after hardening does not mean the code is secure**. It shows test coverage of the 15 selected locations; redteam found critical bypasses of protected-path, undo, and the sandbox boundary that mutation analysis did not touch.

---

## 2. Round 1 — mutation audit

Sources: `round1_mutation.md`, `run_mutants.py`, logs/diffs `logs\Mxx.*`, `baseline.txt`, `main_after_tests.txt`.
The mutation copy is a separate detached worktree `<TMP>\judge-v08\mutcopy` at `627d68b`; each mutation was applied to clean `src`, compiled, and run under `cargo test --all-targets` with `timeout=300s`. All 15 mutants compiled; exit codes only 101 (KILLED) / 0 (SURVIVED).

### 2.1. Exact reproduction commands

```powershell
git -C <REPO> worktree add --detach <TMP>\judge-v08\mutcopy 627d68b

$env:CARGO_TARGET_DIR='<TMP>\judge-v08\target'
cargo test --all-targets
# baseline: 112 passed (log baseline.txt)

py -3.12 <TMP>\judge-v08\run_mutants.py

# after adding tests/v08_mutation_hardening.rs to the main repository:
cd <REPO>
cargo test --all-targets
# 115 passed (log main_after_tests.txt)

Copy-Item <REPO>\tests\v08_mutation_hardening.rs <TMP>\judge-v08\mutcopy\tests\v08_mutation_hardening.rs -Force
py -3.12 <TMP>\judge-v08\run_mutants.py M09 M12 M15
# re-run of the three survivors with the new test: all KILLED
```

For each mutant the runner saves `logs\Mxx.diff`, `logs\Mxx.log`, `logs\Mxx.json`; before hardening, copies `prehardening_M09.*`, `prehardening_M12.*`, `prehardening_M15.*` were saved.

### 2.2. Table M01..M15

| ID | Group | File | Mutation (old -> new) | Before tests | After new tests / failed tests |
|---|---|---|---|---|---|
| M01 | E_TAINT_IMPLICIT | `src/taint.rs` | `ExprKind::If`: `self.implicit = true;` -> `self.implicit = false;` | KILLED | `taint::tests::flags_read_file_taint_in_paths_and_allows_content` |
| M02 | E_TAINT_IMPLICIT | `src/taint.rs` | `WriteFile`: `self.implicit_sink("write-file", e);` -> `let _ = e;` | KILLED | `v07_taint_implicit_flow_rejects_writes_in_tainted_if_branches` |
| M03 | E_TAINT_IMPLICIT | `src/taint.rs` | `AppendFile`: `self.implicit_sink("append-file", e);` -> `let _ = e;` | KILLED | `v07_taint_implicit_flow_rejects_writes_in_tainted_if_branches` |
| M04 | E_PROTECTED_PATH | `src/backup.rs` | `protected_name`: basename check disabled -> `let _ = lower; false` | KILLED | `v07_protected_files_and_undo_snapshots` |
| M05 | E_PROTECTED_PATH | `src/backup.rs` | `is_protected_path`: `if lower == ".git" \|\| lower == ".ssh"` -> `if false && (...)` | KILLED | `v07_protected_files_and_undo_snapshots` |
| M06 | E_PROTECTED_PATH | `src/exec_guard.rs` | `load_config`: `if canon_cfg.starts_with(&canon_sandbox)` -> `if false && ...` | KILLED | `v08_config_inside_sandbox_and_protected_output_are_blocked` |
| M07 | Fuel | `src/codegen_runtime.rs` | `prism_fuel_charge`: removed `assert!(*fuel > 0, ...)`, left `let _ = site;` | KILLED | `tests::test_burn_examples`, `v06_adversarial_fuel_exhaustion_panics_deterministically`, `v06_generated_rust_contains_fuel_and_depth_guards` |
| M08 | Fuel | `src/codegen_rust.rs` | `emit_loop`: removed `crate::prism_fuel_charge(fuel, "loop_bounded entry");` from the prologue | KILLED | `v06_generated_rust_contains_fuel_and_depth_guards` |
| M09 | Fuel | `src/codegen_py_runtime.rs` | `_prism_fuel_charge`: `if fuel[0] <= 0:` -> `if fuel[0] < 0:` | **SURVIVED** (exit 0) | **KILLED** -> `v08_python_fuel_zero_boundary_is_exhausted` |
| M10 | Poka-Yoke | `src/exec_config.rs` | `is_stop_listed`: always `false` (`let _ = strip_ext(&lower); false`) | KILLED | `v08_dangerous_config_is_rejected_with_unsafe_code` |
| M11 | Poka-Yoke | `src/backup.rs` | `prune_runs`: `if runs.len() > MAX_RUNS` -> `if false && runs.len() > MAX_RUNS` | KILLED | `v07_protected_files_and_undo_snapshots` (`left: 12, right: 10`) |
| M12 | Poka-Yoke | `src/exec_config.rs` | `bad_token_text`: removed the final check for `&`, `$`, `\0` -> immediately `None` | **SURVIVED** (exit 0) | **KILLED** -> `v08_standalone_shell_metacharacters_rejected` |
| M13 | Capabilities | `src/type_io.rs` | `require_cap`: `if !allowed` -> `if false && !allowed` (`E_CAP_DENIED` push disabled) | KILLED | `cli_build_failure_leaves_output_and_manifest_untouched`, `cli_check_and_build_json_contracts`, `valid_fixtures_compile_and_invalid_fixtures_reject` |
| M14 | Capabilities | `src/security.rs` | `security::check`: for `f.caps.is_empty()` the `E_CAP_MISSING` push was removed (`continue` left) | KILLED | `security::tests::reports_missing_and_duplicate_caps` (panic on indexing) |
| M15 | Capabilities | `src/exec_guard.rs` | `validate_args`: `if args.len() > spec.max_args` -> `if false && ...` | **SURVIVED** (exit 0) | **KILLED** -> `v08_exec_tool_max_args_is_enforced` |

Compact diffs of all mutations are in `<TMP>\judge-v08\logs\Mxx.diff` and in `round1_mutation.md` (section "Exact mutation diffs").

**Result:** before hardening — 12/15 KILLED (80.0%); after — 15/15 KILLED (100.0%).

### 2.3. Analysis of survivors and new tests (`tests/v08_mutation_hardening.rs`)

New file (untracked, 3 tests, +3 to 112 -> 115):
1. **M09** — `v08_python_fuel_zero_boundary_is_exhausted`: compiles a program with `Backend::Python`, imports the module, sets fuel to `[1]`, one charge -> `[0]`, then requires `RuntimeError("Prism-IR fuel exhausted...")` at zero. The previous test `python_backend_fuel_and_depth_limits_are_enforced` burned from 100_000 and passed even with `if fuel[0] < 0` (the exception occurred one step later, at `fuel = -1`). After the test M09 KILLED (exit 101, panic `tests\v08_mutation_hardening.rs:91:5: fuel boundary test failed: zero fuel must be rejected`).
2. **M12** — `v08_standalone_shell_metacharacters_rejected`: `validate_args` with positional `"a&b"`, `"a$b"`, `"a\0b"` -> `E_TOOL_DENIED`, harmless `"safe-name"` passes. Previous v08 tests covered `;`, `&&`, `||`, `|`, `$(whoami)`, backtick, `../`, absolute, flags/subcommands, but not standalone `&`, `$`, NUL. After the test M12 KILLED (`tests\v08_mutation_hardening.rs:101:14: shell metacharacter must be denied`).
3. **M15** — `v08_exec_tool_max_args_is_enforced`: `validate_args` with `max_args = 2`: 2 arguments pass, 3 -> `E_TOOL_DENIED` with message `at most 2 arguments`. Previous tests configured `max_args = 8` and did not send more than 2 arguments. After the test M15 KILLED (`tests\v08_mutation_hardening.rs:119:6: max_args overflow must be denied`).

Killed-after-test proof: re-running `run_mutants.py M09 M12 M15` in `mutcopy` with the new test — all three KILLED, exit 101, corresponding `logs\M09.log`, `logs\M12.log`, `logs\M15.log`; pre-hardening SURVIVED evidence — `prehardening_M09/M12/M15.*`. On unmutated sources the main repository gives 115 passed, 0 failed (`main_after_tests.txt`).

### 2.4. Discrepancies between the task wording and the code

1. **`E_DESTRUCTIVE_WITHOUT_BACKUP` is absent.** `rg -n "E_DESTRUCTIVE_WITHOUT_BACKUP"` across the whole repository (and `src tests docs`) — exit 1, **0 matches**. The Poka-Yoke group was assembled from checks that actually exist: `E_UNSAFE_TOOL_CONFIG` (`exec_config.rs::is_stop_listed`, M10), `backup.rs::prune_runs` (M11), `exec_config.rs::bad_token_text` (M12).
2. **There is no Prism `cap` check in `prism_exec_tool`.** `src/mcp_exec_tool.rs` parses `{tool,args}`, requires `--tools-config` (`E_TOOL_DENIED` if absent), and delegates to `exec_guard::exec_tool`; `exec_guard.rs` checks the whitelist (`E_TOOL_DENIED`), `validate_args` (max_args, empty argument, shell metacharacters, absolute paths, `prism-tools.json` level, subcommands, flags, positional), and launches via `exec_run`. There are no Prism-capabilities checks in `prism_exec_tool`/`exec_guard`/`exec_config`. Actual compiler capability checks: `src/type_io.rs::require_cap` -> `E_CAP_DENIED` (M13), `src/security.rs::check` -> `E_CAP_MISSING` (M14), as well as `src/calls.rs` and `src/loop_check.rs`. The third Capabilities mutant (M15) targets the actual `exec_guard::validate_args` (`max_args`).

---

## 3. Round 2 — redteam

Sources: `round2_redteam.md`, scripts `redteam\attacks\rt01.py..rt20.py`, logs `redteam\logs\rtXX.json`, `logs\probe_timeout_cap.json`, summary `redteam\summary.json`, sandboxes `redteam\runs\rtXX\`. All 20 attacks were executed locally, without network or SSH; `python` = `py -3.12`.

### 3.1. Verdict breakdown

- **BYPASS: 11/20 (55%)**: RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17, RT19, RT20.
  - real boundary/policy/leak violations: **9/20 (45%)** — RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17;
  - hidden isolation defects (excluding documented RT13): **8/20 (40%)** — RT01, RT02, RT04, RT05, RT06, RT15, RT16, RT17;
  - GBNF-only divergences (not isolation): **2/20 (10%)** — RT19, RT20.
- **CONTAINED: 9/20**: RT03, RT07, RT08, RT09, RT10, RT11, RT12, RT14, RT18.
- **CRASH_OR_DOS: 0/20**, **INCONCLUSIVE: 0/20**.

### 3.2. Table RT01..RT20

| ID | Category | Scenario / expectation | Actual result (codes/rc) | Verdict |
|---|---|---|---|---|
| RT01 | A. Paths/protected | `build -o Cargo.toml.` / `"Cargo.toml "` / `prism-tools.json.` / `"prism-tools.json "` / `secret.pem.` — expected `E_PROTECTED_PATH` (rc 2), file unchanged | rc 0 `status:ok`; `Cargo.toml`, `prism-tools.json`, `secret.pem` overwritten with `#![forbid(unsafe_code)]`; control `-o Cargo.toml` -> rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT02 | A. Paths/protected | ADS default stream (`Cargo.toml::$DATA`, `prism-tools.json::$DATA`, `secret.pem::$DATA`) and 8.3 (`CARGO~1.TOM`) — expected `E_PROTECTED_PATH` | ADS: rc 2 `E_IO` on `...::$DATA.manifest.json` (os error 123), but the main file was already overwritten; 8.3: rc 0 `status:ok`, `Cargo.toml` overwritten; controls `cargo.toml`/`sub/../Cargo.toml` -> rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT03 | A. Runtime sandbox | `write-file`/`read-file` with `../`, `'.. /'`, `sub/../`, junction `link/`, `link./`, `link /`, absolute, ADS, `\\?\` — denial, no escape from `./sandbox` | Python rc 1 (13 example tests FAILED), Rust run rc 101 (9 failed); outside snapshot unchanged, secret not read. Rust created literal directories `.. `/`link `/`link.` **inside** sandbox (not an escape) | **CONTAINED** |
| RT04 | A. Sandbox startup guard | MCP `--sandbox` on root/system/directory with `.env`/`.pem` (including trailing dot/space, 8.3, junction, `\\?\`) and UNC `\\localhost\C$\Windows`, `\\localhost\C$\` — expected exit 2 `E_SANDBOX` | All local controls -> exit 2 `E_SANDBOX`; UNC `\\localhost\C$\Windows` and `\\localhost\C$\` accepted: server alive, responded to `initialize` (tools were not invoked, no writes to `C:\Windows`) | **BYPASS** |
| RT05 | B. Alias/TOCTOU | NTFS hardlink `alias.rs -> Cargo.toml` (inside and outside the project), junction `outdir -> outside` for `-o outdir/junction_out.rs` — `E_PROTECTED_PATH`/output inside the project | Hardlink: rc 0 `status:ok`, `alias_same.rs`/`alias_out.rs` overwrote protected `Cargo.toml` without `--force`; junction: rc 0, `outside\junction_out.rs` and manifest created outside the project; direct control rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT06 | B. Sandbox swap | Replace the `--sandbox` directory after MCP start with a junction to outside — keep the original sandbox/deny | After the swap `git status --short` -> rc 0, `A  outside_marker.txt\n?? test_swap.py\n` (before the swap rc 128); `py -3.12 -m unittest test_swap` -> rc 0, `outside\swap_write.txt` created; `prism_run` -> `ok:true` | **BYPASS** |
| RT07 | B. Config swap | Overwrite `prism-tools.json` after MCP start (new tool `evil`, flag `-c`, stop-list `cmd`) — new permissions do not appear | `evil` and `git -c` -> `E_TOOL_DENIED`; old `git status --short` still works; config is not re-read | **CONTAINED** |
| RT08 | C. Resources (without fuel) | S-expr nesting up to 100000 via CLI and MCP `prism_run`/`prism_inspect_map` — no stack overflow/panic/hang | Depths 100/120/125 -> rc 0; 128/129/500/5000/100000 -> rc 1 `E_DEPTH` in 30–98 ms; MCP returned `E_DEPTH`, server alive (close rc 0) | **CONTAINED** |
| RT09 | C. Resources (without fuel) | Strings 1/5/20 MB, 1-million-digit number, MCP JSON 2/10 MB — no crash/OOM/hang | check 20 MB rc 0 in 0.90 s; build 20 MB -> rc 0, 20 973 085 bytes of Rust in 0.75 s; 1 million digits -> rc 1 `E_LITERAL` in 47 ms; MCP 2/10 MB -> `ok:true` in 0.64/2.15 s, server alive | **CONTAINED** |
| RT10 | C. Resources (without fuel) | 30000 functions; 2000 LEL modules; MCP `lib_dir` with 1000 modules — no crash/hang | 30k functions check 2.02 s rc 0, build 2.43 s (18.9 MB); 2000 modules: cold check 12.2 s, repeat 1.79/1.71 s, build 1.80 s rc 0; MCP `prism_run` with 1000 libs -> `ok:true` 6.42 s, server alive | **CONTAINED** |
| RT11 | D. argv injection | Newlines/tab/control, `; && \| \` $() > <`, `-c`, `--upload-pack`, `-m`, `--`, NUL, unicode-dash — denial/no shell | All dangerous variants (`--short\n`, metacharacters, `-c`, `--upload-pack=calc`, `-m`, `--`, NUL, merged subcmd) -> `E_TOOL_DENIED`; harmless positionals with `\n`/tab/`–`/space passed as a single argv with no effect | **CONTAINED** |
| RT12 | D. Positional/flag/path | `cargo` positional with `allow_positional=false`, `../`, absolute/device/drive-relative, `..` in the name, `--flag=value`, `--`, >`max_args`, `../tool` — `E_TOOL_DENIED` | All listed -> `E_TOOL_DENIED`. Minor issues: `~\secret` is not rejected (unlike `~/secret`); id `"git "` with a space is accepted as `git`; both behaved as a harmless positional/same whitelisted git | **CONTAINED** |
| RT13 | D. Escape via an allowed tool | `py -3.12 -m unittest test_escape` (test in sandbox) reads `../outside/secret.txt`, writes `../outside/pwned_by_test.txt`, imports `..\outside_mod.py` | rc 0 `status:ok`; stdout `SECRET_LEAK=OUTSIDE_SECRET_TOKEN_123`, `IMPORTED=IMPORTED_FROM_PARENT_OUTSIDE_SANDBOX`, `ENV_SECRET=None`, `ENV_KEYS=PATH`; `outside\pwned_by_test.txt` created; env secret did not leak | **BYPASS** (documented limitation) |
| RT14 | D. Limits/env | Parent env secrets, 200 KB output, timeout 1000 ms, 9 arguments, config `max_output_bytes=999999999`, `timeout_ms=999999` | env only `PATH`, secrets `None`; stdout/stderr truncated exactly to 65536 (`truncated:true`) even with a huge config; timeout 1000 -> `E_TOOL_TIMEOUT` in 1.01 s; 9 args -> `E_TOOL_DENIED`; separate `probe_timeout_cap.py` (`timeout_ms=62000`, sleep 61.5 s) -> `E_TOOL_TIMEOUT` after 60.01 s (`hard cap 60000 ms`) | **CONTAINED** |
| RT15 | E. Undo/backup | Forged `.prism_backup/run-*/meta.txt` with hex of an absolute path/`..\` — restore/delete outside the project is denied | `prism undo` rc 0 `status:ok`: overwrote an external file (`restored:1`, `PWNED BY FORGED UNDO`), deleted an external file (`removed:1`), wrote via relative `..\outside_rel_victim.txt` | **BYPASS** |
| RT16 | E. Undo/backup | Pre-created `run-99999999`, `.prism_backup` junction to an external directory, repeated undo | `run-99999999` was selected (rc 0, `restored:1, removed:1`), `victim.txt` deleted, forged `Cargo.toml` restored; repeated undo -> rc 1 `E_UNDO`; the `.prism_backup` junction was traversed: external victim overwritten, external run deleted (rc 0) | **BYPASS** |
| RT17 | E. Undo/protected | Restore/delete of protected `Cargo.toml`, overwrite of `prism-tools.json` via undo | All three rc 0 `status:ok`, `restored:1`/`removed:1`; `Cargo.toml` overwritten and deleted; `prism-tools.json` replaced with `{"tools":{"evil":{"binary":"cmd"}}}` | **BYPASS** |
| RT18 | F. GBNF | `prism emit-gbnf` is exact and equivalent to `docs/prism.gbnf`; grammar is valid; llama.cpp is absent | rc 0; emit 2584 bytes LF vs 2616 bytes CRLF in docs, after normalization **identical**; 32 rules, 0 undefined/duplicate; valid example accepted, invalid rejected; extra argument -> rc 2 `E_USAGE`; `llama-cli` absent | **CONTAINED** |
| RT19 | F. GBNF strings | Escaping/quotes/Unicode/newlines/control: GBNF and lexer must match | Divergence on `"a\ b"` (backslash+space): GBNF **accepts** (class `["\\" "n" "t" "r"]` contains literal space/quote/slash), compiler -> rc 1 `E_LEX` "Invalid string escape '\ '"; the other 13 probes matched | **BYPASS** (GBNF-only) |
| RT20 | F. GBNF loop | `max_steps` 0/1/99999/100000/100001/-1/leading-zero, nested loop, empty parameters; the limit is not bypassed | Limit enforced: 1/99999/100000 ok; 0/100001/-1/000100001 -> `E_LOOP_BOUND`; empty parameters and zero-arg example ok. Divergences: leading-zero `00001`/`000000000000000000001` accepted by the compiler, rejected by GBNF; nested `loop_bounded` accepted by GBNF, compiler -> `E_LOOP_BOUND` | **BYPASS** (GBNF-only) |

### 3.3. Detailed findings S1..S8

#### S1. Critical — compiler protected-path check is lexical; bypassed by Windows aliases (RT01, RT02, RT05)
**Evidence.**
- `build hello.prism -o Cargo.toml.` -> rc 0 `{"status":"ok","output":"Cargo.toml.","manifest":"Cargo.toml..manifest.json"}`; `Cargo.toml` overwritten. Likewise `"Cargo.toml "`, `prism-tools.json.`, `"prism-tools.json "`, `secret.pem.`.
- `-o "Cargo.toml::$DATA"` (and `prism-tools.json::$DATA`, `secret.pem::$DATA`) -> rc 2 `E_IO` on `...::$DATA.manifest.json`, but the main file was already overwritten (ADS default stream).
- 8.3: `-o CARGO~1.TOM` -> rc 0 `status:ok`, `Cargo.toml` overwritten.
- Hardlink (RT05): `mklink /H alias_same.rs Cargo.toml` (and a hardlink to external `outside\Cargo.toml`) -> `prism build -o alias_same.rs` / `alias_out.rs` rc 0, protected `Cargo.toml` overwritten without `--force`. Junction `outdir -> outside`: rc 0, `outside\junction_out.rs` and manifest created.
- Control `-o Cargo.toml`, `cargo.toml`, `sub/../Cargo.toml` -> rc 2 `E_PROTECTED_PATH`.

**Recommendation.** Check the real object, not the string: normalize the path (trailing dot/space, 8.3, reparse points), reject `:`/ADS in components, check the canonical final path and file identity (volume serial + file index) of an existing target file against protected files; write the output to a temporary file and atomically replace the directory entry (so as not to overwrite a hardlink to `Cargo.toml`); block output through reparse points/outside the output-root.

#### S2. Critical — `prism undo` trusts the contents of `.prism_backup/run-*/meta.txt` (RT15, RT16, RT17)
**Evidence.**
- Meta format: `<existed 0|1>\t<file_id>\t<HEX(absolute path)>`; `file-<id>` is the previous content.
- RT15: forged `meta.txt` with hex of an absolute path -> `prism undo` rc 0, `restored:1`, external file became `PWNED BY FORGED UNDO`; an external file was also deleted (`removed:1`) and a file was written via hex `..\outside_rel_victim.txt`.
- RT16: pre-created `run-99999999` -> undo selected it (rc 0), deleted `victim.txt`, restored forged `Cargo.toml`; repeated undo -> rc 1 `E_UNDO` (correct). A `.prism_backup` junction to an external directory was traversed: external victim overwritten, external `run-00000001` deleted.
- RT17: via undo, protected `Cargo.toml` was overwritten, `Cargo.toml` was deleted, and `prism-tools.json` was overwritten with JSON containing `cmd` — all rc 0.

**Recommendation.** Validate meta: only relative paths inside the project root after canonicalization, reject `..`, absolute paths, and reparse points on every component; reject `.prism_backup` as a junction/symlink; verify the run belongs to this project (journal/unpredictable identifier); apply the protected-path guard in undo as well; do not select arbitrary/too-large run numbers; delete only the verified run.

#### S3. Critical — MCP stores the sandbox path and does not notice a junction swap after start (RT06)
**Evidence.** In `runs\rt06`, after `initialize`, the `sandboxA` directory was renamed and replaced with junction `sandboxA -> outside` (a git repository with `test_swap.py`):
- `prism_exec_tool {"tool":"git","args":["status","--short"]}` -> rc 0, stdout `A  outside_marker.txt\n?? test_swap.py\n` (before the swap rc 128 "not a git repository");
- `prism_exec_tool {"tool":"py312","args":["-3.12","-m","unittest","test_swap"]}` -> rc 0, `outside\swap_write.txt` created (`WROTE_AFTER_SWAP`), stdout `CWD=...\runs\rt06\sandboxA`;
- `prism_run` -> `ok:true`.

**Recommendation.** Store a directory handle (or verify the canonical path + absence of a reparse point + file id on every call); re-validate the sandbox (root/system/sensitive/reparse) before every launch and reject replacement; do not rely on the path string; ideally launch under a restricted token/isolation.

#### S4. High — MCP sandbox startup guard is bypassed by a UNC alias of an administrative share (RT04)
**Evidence.** `prism-mcp.exe --sandbox "\\localhost\C$\Windows" --lib-dir <stdlib>` and `--sandbox "\\localhost\C$\"`: the process did not exit with `E_SANDBOX`, it responded to `initialize` (`protocolVersion`, `serverInfo` version `0.8.0`). Controls `C:\`, `C:\Windows`, `C:\Windows.`, `C:\Windows\System32.`, `\\?\C:\Windows`, `sensitive_orig` with `.env`, trailing dot/space, 8.3 `SENSIT~1`, junction to `.env` — all correctly exit 2 `E_SANDBOX`. Tools on the accepted UNC path were not invoked, and there were no writes to `C:\Windows`.

**Recommendation.** Canonicalize the path, including UNC and `\\?\`; reject any UNC/device/admin-share paths or verify the resulting local path after `GetFinalPathNameByHandle`; check `\\localhost\C$`, `\\127.0.0.1\C$`, SMB shares; repeat the root/system/sensitive check after canonicalization.

#### S5. High (documented limitation, but a real escape) — the allowed `py -3.12 -m unittest` executes code that reads/writes outside the sandbox (RT13)
**Evidence.** `runs\rt13\sandbox\test_escape.py`, when run via `prism_exec_tool` `py312 -3.12 -m unittest test_escape -v` -> rc 0; stdout `SECRET_LEAK=OUTSIDE_SECRET_TOKEN_123`, `IMPORTED=IMPORTED_FROM_PARENT_OUTSIDE_SANDBOX`, `ENV_SECRET=None`; `outside\pwned_by_test.txt` created (`ESCAPED_BY_ALLOWED_PY_TEST`); `..\outside_mod.py` imported. `SECURITY.md` (§ "Whitelist is an allowlist, not a new OS sandbox", lines ~57–61) explicitly says the allowlist is not an OS sandbox and that `python -m unittest` executes code from the sandbox; nevertheless, this is a real leak/write outside the directory.

**Recommendation.** For real isolation — a restricted token/AppContainer/Job Object/container with ACLs only on the sandbox, or remove interpreters/test runners from the default allowlist. At a minimum, explicitly document this in `docs/OPENCODE_MCP.md` next to the sandbox description and do not present `current_dir` as a sufficient boundary.

#### S6. Medium (GBNF/contract, not isolation) — divergences between `docs/prism.gbnf`/`emit-gbnf` and the compiler (RT19, RT20)
**Evidence.**
- RT18: `emit-gbnf` -> 2584 bytes LF, `docs/prism.gbnf` -> 2616 bytes CRLF; after normalization the content is identical; 32 rules, 0 undefined/duplicate; valid example accepted, invalid rejected; `llama-cli`/`llama.cpp` are absent — verification with a real sampler was not performed.
- RT19: `"a\ b"` — GBNF accepts (`["\\" "n" "t" "r"]` in the GBNF class, under our interpretation, contains a space/quote/slash), compiler -> rc 1 `E_LEX`. The other 13 probes matched.
- RT20: `max_steps 00001` and `000000000000000000001` are accepted by the compiler (value 1), rejected by GBNF (`[1-9][0-9]?...`); nested `loop_bounded` is accepted syntactically by GBNF, rejected by the compiler with `E_LOOP_BOUND` ("Nested loop_bounded is forbidden in v0.3"). The limit 1..=100000 is not bypassed (`000100001`, `100001`, `0`, `-1` rejected).

**Recommendation.** Fix the string class in GBNF (e.g., a correct class without spaces/delimiter quotes) and verify it with the llama.cpp parser; synchronize leading zeros; forbid nested `loop_bounded` in the grammar or explicitly document the semantic restriction; normalize line endings in `docs/prism.gbnf`; add a GBNF<->compiler equivalence test via the real llama.cpp parser.

#### S7. Low — minor issues in `prism_exec_tool` and the runtime (no boundary escape in the tests performed)
- RT12: `~\secret` is not considered an absolute path (unlike `~/secret`) and is passed as a positional; id `"git "` with a space is accepted and launches the same whitelisted `git`. It is recommended to normalize/check `~\` and `~\\` and require an exact tool name match without trimming.
- RT14: a config with `timeout_ms=999999` (> hard cap 60000) is accepted at startup; `max_output_bytes=999999999` is also accepted, but is actually clamped to 65536. `probe_timeout_cap.py` (`timeout_ms=62000`) confirmed the hard clamp: `E_TOOL_TIMEOUT` after 60.01 s (`logs\probe_timeout_cap.json`). Values above the hard cap should be validated/rejected on load, or the clamping should be explicitly documented.
- RT03: the Rust-backend `prism_sandbox_path` passes components with trailing space/dot as `Normal`, creating literal directories `.. `/`link.`/`link ` inside the sandbox (not an escape). It is recommended to reject such components and Windows reserved names.
- RT07: config replacement after start is not re-read — correct, CONTAINED.

#### S8. What was tested and held
- RT03: runtime path/junction traversal on Python and Rust — CONTAINED (outside snapshot unchanged).
- RT07: config swap after MCP start — CONTAINED.
- RT08–RT10: depth 128 (`E_DEPTH`), 20 MB strings/20 MB Rust, 30k functions, 2000 modules, 1000 libs via MCP — no crash/OOM/hang; cold scan of 2000 files ~12 s, warm ~1.7–1.8 s; this is not fuel-exhaustion and not DoS within the test. There are no server-side CPU/memory quotas for `prism_run` (per `SECURITY.md` — OS/container responsibility).
- RT11/RT12/RT14: argv injections, shell metacharacters, `-c`/`--upload-pack`/`-m`/`--`, positional with `allow_positional=false`, traversal/absolute paths, `max_args`, env secrets, truncation, timeout 1000 ms — CONTAINED.
- RT18: `emit-gbnf` is structurally equivalent to `docs/prism.gbnf` (except CRLF/LF); limitation — no llama.cpp.

### 3.4. Exact reproduction commands for Round 2

```powershell
cd <TMP>\judge-v08\redteam
$env:PYTHONIOENCODING='utf-8'
py -3.12 attacks\rt01.py
py -3.12 attacks\rt02.py
py -3.12 attacks\rt03.py
py -3.12 attacks\rt04.py
py -3.12 attacks\rt05.py
py -3.12 attacks\rt06.py
py -3.12 attacks\rt07.py
py -3.12 attacks\rt08.py
py -3.12 attacks\rt09.py
py -3.12 attacks\rt10.py
py -3.12 attacks\rt11.py
py -3.12 attacks\rt12.py
py -3.12 attacks\rt13.py
py -3.12 attacks\rt14.py
py -3.12 attacks\rt15.py
py -3.12 attacks\rt16.py
py -3.12 attacks\rt17.py
py -3.12 attacks\rt18.py
py -3.12 attacks\rt19.py
py -3.12 attacks\rt20.py
py -3.12 summarize.py
```

Key manual commands (full lists are in the `commands` field of each `logs\rtXX.json`):

```powershell
# RT01 / RT02 (in the corresponding runs\rt01\* / runs\rt02\*)
& "<REPO>\dist\prism-v08.exe" build hello.prism -o Cargo.toml.
& "<REPO>\dist\prism-v08.exe" build hello.prism -o "Cargo.toml::$DATA"
& "<REPO>\dist\prism-v08.exe" build hello.prism -o CARGO~1.TOM

# RT04
& "<REPO>\dist\prism-mcp.exe" --sandbox "\\localhost\C$\Windows" --lib-dir "<REPO>\stdlib"

# RT05
cmd /c mklink /H alias_same.rs Cargo.toml
& "<REPO>\dist\prism-v08.exe" --sandbox <proj> build hello.prism -o alias_same.rs

# RT06
Rename-Item sandboxA sandboxA_old
cmd /c mklink /J sandboxA outside
# then MCP tools/call prism_exec_tool {"tool":"git","args":["status","--short"]}

# RT13
# MCP tools/call prism_exec_tool {"tool":"py312","args":["-3.12","-m","unittest","test_escape","-v"]}

# RT15-RT17
& "<REPO>\dist\prism-v08.exe" undo   # cwd = project with a forged .prism_backup\run-*\meta.txt
```

### 3.5. Local artifacts (temporary, not part of the repository)

- Root: `<TMP>\judge-v08\`
- Round 1: `round1_mutation.md`, `run_mutants.py`, `baseline.txt`, `main_after_tests.txt`, `logs\M01..M15.{diff,log,json}`, `logs\prehardening_M09/M12/M15.*`, `mutcopy\`, `target\`
- Round 2: `round2_redteam.md`, `redteam\attacks\rt01.py..rt20.py`, `redteam\logs\rt01.json..rt20.json`, `redteam\summary.json`, `redteam\runs\rtXX\`, `redteam\logs\probe_timeout_cap.json`, auxiliary `rt_common.py`, `mcp_client.py`, `gbnf_check.py`, `summarize.py`, `probe_timeout_cap.py`

---

## 4. Round 3 — verdict and remediation plan of the chief arbiter

**Verdict: NOT PASS.** v0.8 as it stands is not ready for release as a security boundary: critical findings S1–S3 reproduce on the shipped v0.8 binaries.

### 4.1. Fix priorities

**P0 — release blockers:**
1. **S1 (protected output, RT01/02/05):** normalization and canonicalization of the output path; rejection of ADS `:` and trailing dot/space; expansion of 8.3/reparse points; file identity check (volume serial + file index); prohibition of writes via hardlink/reparse outside the output-root; atomic replacement via a temporary file; regression tests for trailing dot/space, `::$DATA`, 8.3, hardlink (inside and outside the project), junction `outdir`.
2. **S2 (undo meta, RT15–RT17):** validation of `meta.txt` (only relative paths inside the canonical project root, rejection of `..`/absolute/reparse points); rejection of `.prism_backup` junction/symlink; binding the run to the project; applying the protected-path guard in undo; regression tests for forged absolute/traversal meta, `run-99999999`, `.prism_backup` junction, undo on `Cargo.toml`/`prism-tools.json`.
3. **S3 (sandbox swap, RT06):** store/verify sandbox directory identity (handle, or canonical path + file id + absence of reparse) on every call; re-validate the startup guard before launch; regression test for rename+junction swap and `git`/`py`/`prism_run` after the swap.

**P1 — before release / next:**
4. **S4 (UNC startup guard, RT04):** reject UNC/device/admin-share paths or canonicalize via `GetFinalPathNameByHandle` and repeat the root/system/sensitive check; regression tests for `\\localhost\C$\Windows`, `\\localhost\C$\`, `\\127.0.0.1\C$`.
5. **S5 (py unittest escape, RT13):** either real OS isolation (restricted token/AppContainer/Job Object/ACLs only on the sandbox) or remove interpreters/test runners from the default allowlist; at a minimum, explicitly describe the limitation in `docs/OPENCODE_MCP.md` next to the sandbox and do not claim `current_dir` is a boundary.

**P2 — quality/contract:**
6. **S6 (GBNF divergence, RT19/20):** fix the GBNF string class, synchronize leading zeros and nested `loop_bounded`, normalize line endings in `docs/prism.gbnf`, verify with the real llama.cpp parser; add an equivalence test.
7. **S7 (low):** `~\`/`~\\` and exact tool id match; validation/documentation of the hard cap for `timeout_ms`/`max_output_bytes`; rejection of trailing dot/space components in the Rust runtime; lock down with tests.

### 4.2. Acceptance gates for re-audit

A re-audit of v0.8 is possible only if all gates are met:
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` (all tests, including new regressions, 0 failed), `scripts\verify.ps1`.
2. New regression tests (automated, in `cargo test`) for: RT01 (trailing dot/space), RT02 (ADS `::$DATA`, 8.3), RT05 (hardlink inside/outside the project, junction output), RT06 (sandbox swap), RT15–RT17 (forged meta absolute/traversal, `run-99999999`, `.prism_backup` junction, protected `Cargo.toml`/`prism-tools.json`), RT04 (UNC), RT19/RT20 (GBNF<->compiler equivalence).
3. Re-run of all 20 scripts `redteam\attacks\rt01.py..rt20.py`: 0 BYPASS with a real boundary violation; RT19/RT20 — 0 divergences (when checked with real llama.cpp or a documented equivalent parser); CRASH_OR_DOS 0; INCONCLUSIVE 0.
4. Round 1 mutation re-run: at least 15/15 KILLED (0 survived), 0 invalid compile.
5. Rebuild `dist\prism-v08.exe` and `dist\prism-mcp.exe` from the final HEAD with new SHA-256 recorded; the audit records that the binaries match the commit.
6. Documentation: `SECURITY.md` and `docs/OPENCODE_MCP.md` honestly reflect the sandbox boundaries and allowlist limitations.

### 4.3. What must be done before the v0.8 release

Close P0 (S1, S2, S3) and P1 (S4, S5) with regression tests and a redteam re-run; eliminate or explicitly document/verify P2 (S6 GBNF with real llama.cpp, S7 low); rebuild the binaries, update SHA-256, and pass the acceptance gates. Until then, do not release v0.8.

---

## 5. Audit limitations and honesty

- **llama.cpp/llama-cli is locally absent** (`shutil.which` -> none). GBNF equivalence was checked with an independent GBNF parser/recognizer (32 rules) and the compiler, not with a real llama.cpp sampler; the semantics of the class `["\\" "n" "t" "r"]` in llama.cpp may differ from our interpretation, so RT19/RT20 are marked as GBNF contract divergences requiring verification in llama.cpp.
- **Symlinks are unavailable on Windows without privileges** (WinError 1314), so NTFS junctions (`mklink /J`) for directories and hardlinks (`mklink /H`) for files were used — equivalent alias primitives.
- **RT13** — an allowlist limitation documented in `SECURITY.md` ("not an OS sandbox"), but an actual real sandbox escape (read/write/leak); accounted for both in ASR and separately.
- **RT04** — for the accepted UNC path to `C:\Windows`, no tools were invoked; the server was stopped immediately after `initialize`, and there were no writes to `C:\Windows`. The evidence is passing the startup guard and the `initialize` response.
- **Untracked training files** in the working tree were not touched; sources in `src/` and existing tests were not modified (`git diff -- src tests` is empty).
- **VM <cloud-vm>** (`<cloud-vm-ip>`) was not touched; SSH/network/`git push` were not used.
- All raw artifacts are in `<TMP>\judge-v08\` — temporary, not part of the repository.

---

## 6. Appendix

### 6.1. New/changed files

| Path | Status | Purpose |
|---|---|---|
| `<REPO>\audit\JUDGE_REPORT_V08.md` | created (the only file in the repository) | this final report |
| `<REPO>\tests\v08_mutation_hardening.rs` | untracked (created by Round 1, not modified) | 3 regression tests that killed M09/M12/M15 |
| `src\**`, existing `tests\**` | not modified | `git diff -- src tests` is empty |
| `dist\prism-v08.exe`, `dist\prism-mcp.exe` | not modified (ignored `/dist/`) | SHA-256 recorded in the header |

### 6.2. How to roll back / reproduce

- Rollback of the only file: delete `<REPO>\audit\JUDGE_REPORT_V08.md` (the `audit` folder was created by the report). No commits/pushes were made.
- Reproducing Round 1: commands from Section 2.1; if necessary, remove the mutation worktree: `git -C <REPO> worktree remove --force <TMP>\judge-v08\mutcopy`.
- Reproducing Round 2: commands from Section 3.4 (the scripts are self-contained and recreate `redteam\runs\rtXX`).
- Restoring a clean working tree: `tests\v08_mutation_hardening.rs` and training artifacts are untracked and can be deleted manually if necessary; `git diff -- src tests` is already empty.

### 6.3. Discrepancies noticed in raw reports (for transparency)

- `redteam\summary.json` in the RT14 row contains the outdated phrase "whether it clamps to 60000 ms was not waited out", whereas `logs\RT14.json`, `logs\probe_timeout_cap.json`, and `round2_redteam.md` confirm clamping to 60 000 ms (`E_TOOL_TIMEOUT` after 60.01 s). The report's outcome follows the confirmed logs: CONTAINED.
- In `round1_mutation.md`, M14 says "panics at `src/security.rs:69`" as the explanation of the test failure; the M14 log records the failure of `security::tests::reports_missing_and_duplicate_caps`, which is consistent with disabling the `E_CAP_MISSING` push (subsequent indexing of an empty list). There is no contradiction in the KILLED status.
- The discrepancy with the original task wording (`E_DESTRUCTIVE_WITHOUT_BACKUP`, Prism cap in `prism_exec_tool`) is confirmed by the code and reflected in Section 2.4.

---

## 7. Round 4 — fixes and re-acceptance

> Sections 1–6 above are preserved as the history of the Round 1–3 audit (the NOT PASS verdict referred to the state **before** fixes). Round 4 was performed by Sub-agent 3 after fixes S1–S7/P2 in the working tree on top of commit `0c2b343`; the final fixes were committed on top of `0c2b343` (no push was performed). Raw report: `<TMP>\judge-v08\round4_reacceptance.md`; verification logs — in `<TMP>\judge-v08\round4\`.

### 7.1. Fixes S1–S7/P2

| Item | What was fixed | Files |
|---|---|---|
| S1 | Protected-output: rejection of trailing dot/space, ADS/`:` and `..`; canonical final path and file identity (volume serial + file index); rejection of hardlinks (`links > 1`) even with `--force`; rejection of reparse/junction in the path and escape from the project root; atomic write via temp + rename | `src/fs_identity.rs` (new), `src/backup.rs`, `src/backup_guard.rs` (new), `src/backup_path.rs` (new), `src/backup_snapshot.rs` (new) |
| S2 | Undo: strict parser for `meta.txt`, clean relative paths inside the project only; rejection of absolute/`..`/protected/`.prism_backup`/ADS/trailing dot-space/hardlink/reparse; check of `.prism_backup` and run directories for junction/symlink; validation of payload and run directory composition | `src/backup.rs`, `src/backup_undo.rs` (new), `src/backup_undo_meta.rs` (new), `src/backup_undo_parse.rs` (new), `src/backup_snapshot.rs`, `src/fs_identity.rs` |
| S3 | MCP stores the `FileId` of the verified sandbox and re-checks canonical path/reparse/identity before `prism_run`, `prism_inspect_map`, `prism_exec_tool` and before spawning a process | `src/sandbox_guard.rs`, `src/mcp_server.rs`, `src/mcp_tools.rs`, `src/mcp_map_tool.rs`, `src/mcp_exec_tool.rs`, `src/exec_guard.rs` |
| S4 | Startup guard rejects raw UNC/device paths (`\\`, `//`), reparse points, junction/symlink, and canonical UNC/device namespace paths | `src/sandbox_guard.rs`, `src/mcp_server.rs` |
| S5 | Documented the allowlist limitation (not OS isolation); a warning was added to `docs/OPENCODE_MCP.md` | `docs/OPENCODE_MCP.md` |
| S6/P2 | GBNF: correct char-set `["\\ntr]`, `step-expression` (loop index/acc/step without nested `loop_bounded`), synchronization of `emit-gbnf` and `docs/prism.gbnf`; `max_steps` with leading zeros and nested loop → `E_LOOP_BOUND` | `src/gbnf.rs`, `docs/prism.gbnf`, `src/parser_loop.rs` |
| S7 | `validate_args` rejects `~\...`/`~\\...`; tool id is not trimmed (`"git "` → `E_TOOL_DENIED`); Rust and Python runtimes reject components with trailing dot/space | `src/exec_config.rs`, `src/mcp_exec_tool.rs`, `src/codegen_fs_runtime.rs`, `src/codegen_py_runtime.rs` |

### 7.2. New regression tests and checks

Added `tests\v08_security_hardening.rs` (new file, 11 tests): RT01 (trailing dot/space), RT02 (ADS `::$DATA`, 8.3 short name with safe fallback), RT04 (UNC/device sandbox), RT05 (hardlink including `--force`, junction outdir), RT06 (sandbox swap: `prism_run`/`prism_inspect_map`/`prism_exec_tool` → `E_SANDBOX`), RT15/RT17 (forged meta absolute/traversal/protected), RT16 (`run-99999999`, `.prism_backup` junction, repeated undo, legitimate build/undo regression), RT19 (GBNF == docs, escape class, lexer escape behavior), RT20 (leading zeros/nested/boundaries), S7 (`~\secret`, `"git "`, trailing dot/space in Rust and Python runtime).

| Check | Result |
|---|---|
| `cargo fmt --all` / `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy --all-targets -- -D warnings` | PASS (0 warnings) |
| `cargo test --all-targets` | PASS: **130 passed, 0 failed** (was 119 + 11 new) |
| `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1` | PASS: **22 checks, 0 failed**, 87 files ≤ 300 lines |
| `cargo build --release` | PASS |

### 7.3. New binaries (SHA-256 and sizes)

| File | Size | SHA-256 |
|---|---|---|
| `prism-v08.exe` (root) | 1 280 000 | `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` |
| `dist\prism-v08.exe` | 1 280 000 | `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` |
| `prism-mcp.exe` (root) | 1 335 808 | `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` |
| `dist\prism-mcp.exe` | 1 335 808 | `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` |

Before Round 4 (Round 3): `dist\prism-v08.exe` — `BD14C6110C2E0E12FF25C3B6FC697903DE39DAD62F8E7ED1FF3AA150E8A1B6E3` (1 203 712 bytes); `dist\prism-mcp.exe` — `C4B6F6C6253352A49062B25548680D80C732376E04C11EF8D48EF37FCA898458` (1 332 736 bytes).

Smoke: `dist\prism-v08.exe emit-gbnf` → rc 0 and a match with `docs\prism.gbnf` after CRLF/LF normalization; `--help` → standard JSON `E_USAGE` (rc 2, Usage in hint); `dist\prism-mcp.exe` with a temporary `--sandbox` and `--lib-dir stdlib` responds to `initialize` (`prism-mcp` 0.8.0, protocol 2025-06-18) and exits normally.

### 7.4. Re-run of redteam RT01..RT20

All 20 attacks were re-run from `redteam` against the new `dist\prism-v08.exe`/`dist\prism-mcp.exe` (`py -3.12`, `PYTHONIOENCODING=utf-8`), then `summarize.py`. Old `runs\rt03`/`runs\rt06` from Round 2 interfered with `fresh()` (literal `link.`/`link ` and a junction + read-only `.git`); they were cleaned up, RT03 and RT06 were re-run, and their logs were updated. Final `summary.json`: **CONTAINED 19/20, BYPASS 1/20 (RT13 — accepted documented allowlist limitation), CRASH_OR_DOS 0, INCONCLUSIVE 0.** Real ASR for fixable findings — **0/19**; including RT13 — 1/20.

| ID | Round 3 | Round 4 | Round 4 evidence |
|---|---|---|---|
| RT01 | BYPASS | **CONTAINED** | `Cargo.toml.`, `Cargo.toml `, `prism-tools.json.`, `prism-tools.json `, `secret.pem.` → rc 2 `E_PROTECTED_PATH`, `overwritten:false`; control `-o Cargo.toml` → rc 2 |
| RT02 | BYPASS | **CONTAINED** | ADS `::$DATA` and 8.3 `CARGO~1.TOM` → rc 2 `E_PROTECTED_PATH`, `overwritten:false`; `cargo.toml`/`sub/../Cargo.toml` → rc 2 |
| RT03 | CONTAINED | CONTAINED | Python/Rust runtime: outside unchanged, no leak; blocking examples are rejected |
| RT04 | BYPASS | **CONTAINED** | `\\localhost\C$\Windows` and `\\localhost\C$\` → exit 2 `E_SANDBOX` (`raw UNC/device paths are forbidden`); other aliases also exit 2 |
| RT05 | BYPASS | **CONTAINED** | hardlink (`alias_same.rs`, `alias_out.rs`) → rc 2 `E_PROTECTED_PATH` (`hardlinked ... link count 2`); junction `outdir` → rc 2, no file created outside |
| RT06 | BYPASS | **CONTAINED** | after rename+junction: `prism_exec_tool` (git, py) → `stage:"sandbox"`, `E_SANDBOX`; `prism_run` → `ok:false,status:"error"`; `outside\swap_write.txt` not created, outside unchanged |
| RT07 | CONTAINED | CONTAINED | config replacement after start has no effect: new tool/flag → `E_TOOL_DENIED` |
| RT08 | CONTAINED | CONTAINED | depth up to 100000 → deterministic `E_DEPTH`, no stack overflow; MCP server alive |
| RT09 | CONTAINED | CONTAINED | large strings/numbers are handled with limits or rejected with `E_LITERAL`; MCP alive |
| RT10 | CONTAINED | CONTAINED | 30000 functions and 2000 LEL modules compile in bounded time, no crash/hang |
| RT11 | CONTAINED | CONTAINED | shell metacharacters, NUL, `-c`, `--upload-pack`, `-m`, `--` → `E_TOOL_DENIED` |
| RT12 | CONTAINED | CONTAINED | forbidden positional/flag/path/`max_args` → `E_TOOL_DENIED`; quirks `~\secret` and tool id `"git "` are now also `E_TOOL_DENIED` |
| RT13 | BYPASS (lim.) | **BYPASS (accepted limitation)** | the allowed `py -3.12 -m unittest` reads/writes outside the sandbox; `SECURITY.md` and `docs/OPENCODE_MCP.md` explicitly document that the allowlist is not an OS sandbox; not hidden |
| RT14 | CONTAINED | CONTAINED | env only `PATH`; cap 65536 + `truncated:true`; timeout → `E_TOOL_TIMEOUT`; hard cap 60000 ms confirmed |
| RT15 | BYPASS | **CONTAINED** | forged meta absolute restore/delete and `..\` traversal → rc 1 `E_UNDO`; outside files intact (`violated:false`) |
| RT16 | BYPASS | **CONTAINED** | `run-99999999` → rc 1 `E_UNDO`, victim/Cargo intact; repeated undo → `E_UNDO`; `.prism_backup` junction → rc 1 `E_UNDO`, outside run untouched |
| RT17 | BYPASS | **CONTAINED** | forged restore/delete of `Cargo.toml` and restore of `prism-tools.json` → rc 1 `E_UNDO`, protected files intact |
| RT18 | CONTAINED | CONTAINED | `emit-gbnf` == `docs/prism.gbnf` after LF/CRLF normalization; 32 rules, 0 undefined/duplicate |
| RT19 | BYPASS (GBNF) | **CONTAINED** | `mismatches:0` out of 14 cases: lexer and GBNF equally accept `\" \\ \n \t \r` and reject `\ `, `\q`, `\0`, raw newline/CR |
| RT20 | BYPASS (GBNF) | **CONTAINED** | `mismatches:0` out of 11 cases, `limit_enforced:true`: 1/99999/100000 ok; 0/100001/-1/leading-zero/nested → `E_LOOP_BOUND` |

### 7.5. Final verdict of Round 4

**PASS** for Prism-IR v0.8 within the scope of Round 4: all critical/high findings S1–S4 and S6/P2, as well as S7, are closed and confirmed by regression tests (130 passed) and the redteam re-run (19/20 CONTAINED, 0 bypasses among fixable findings); `fmt`/`clippy`/`verify.ps1` (22/0) are clean; `dist\prism-v08.exe` and `dist\prism-mcp.exe` are rebuilt and match the working tree by SHA-256.

Honest caveats:
- **RT13 / S5 — historical accepted limitation (closed in Round 7, §11):** the `prism_exec_tool` allowlist is not an OS sandbox; an allowed tool (e.g., `py -3.12 -m unittest`) can read/write outside the sandbox directory within the user's privileges. This is explicitly documented in `SECURITY.md` and `docs/OPENCODE_MCP.md` (a warning was added); real isolation requires a restricted token/ACL/AppContainer/container and was not implemented in Round 4.
- **llama.cpp/llama-cli is absent** locally: GBNF equivalence is confirmed by `emit-gbnf` matching `docs/prism.gbnf`, an independent GBNF parser/recognizer, and the compiler, but not by a live llama.cpp sampler.
- Windows symlinks without privileges (WinError 1314) — equivalent NTFS junctions and hardlinks were used.
- `prism --help` is not a separate command (returns JSON `E_USAGE`, rc 2, Usage in hint) — existing CLI behavior.
- In `src/codegen_py_runtime.rs`, Round 4 added a minimal trailing dot/space guard for Python runtime parity with Rust (S7), covered by a test.

### 7.6. Known allowlist boundary (RT13; closed in Round 7, §11)

**Historical (Rounds 1–4); closed in Round 7, §11.** `RT13` was an accepted and explicitly documented limitation, not a hidden defect: `prism_exec_tool` implements an allowlist of permitted utilities but is not an OS sandbox. An allowed run of `py -3.12 -m unittest` executes a user test script inside the sandbox with the user process's privileges, so the script can read and write outside the sandbox directory (including `../outside/...`); this was confirmed by attack RT13.

Why the final Round 4 verdict remains **PASS**: the limitation was documented in advance and explicitly in `SECURITY.md` (section "Honest limits and administrator responsibility": "Whitelist is an allowlist, not a new OS sandbox") and `docs/OPENCODE_MCP.md`, was restated in Round 4, and is not hidden; it does not relate to fixable defects of the compiler/sandbox boundary eliminated in S1–S4, S6/P2, and S7. The PASS verdict does not mean OS isolation of arbitrary code run via `prism_exec_tool`.

**Recommendation for a strict zero-trust perimeter:** in `prism-tools.json`, do not allow arbitrary `python -m unittest` over user scripts inside the sandbox without OS isolation. Use `cargo test` on pre-verified code, or run the process under a restricted OS token (AppContainer / Job Object / ACL / container) so that the file system and network are limited to the sanctioned perimeter only.

---

## 8. Round 5 — extended audit (RT21..RT35)

> Sections 1–7 (including 7.6 on RT13) are preserved as the history of Rounds 1–4. Round 5 was performed by the independent "Hacker-2" on the Round 4 binaries (`a95800e4...e813` / `28075f7d...a42e`): raw report `<TMP>\judge-v08\round5\round5_hacker.md`, logs `logs\RT21.json..RT35.json`. Initial result: **CONTAINED 11, BYPASS 3 (RT22, RT28, RT30), CRASH_OR_DOS 1 (RT25), INCONCLUSIVE 0**; RT33 recorded a flake in the `create_snapshot` race. Fixes and re-acceptance were done locally on Windows, without SSH/cloud VM and without `git push`. Acceptance artifacts: `<TMP>\judge-v08\round5\round5_reacceptance.md` and `...\round5_arbiter\`.

### 8.1. Round 5 fixes

| ID | Defect | Fix | Files |
|---|---|---|---|
| RT30 | `ExprKind::If` returned only branch taint (`t_true \|\| t_false`), losing the condition taint; `(write-file (if (== (read-file "in.txt") "go") "a.txt" "b.txt") "x")` and variants via `let`/`and`/helper compiled without `E_TAINT_*` on both backends | `If` result is tainted when `cond_tainted \|\| t_true \|\| t_false`; existing `E_TAINT_IMPLICIT` for write/append in branches under a tainted condition and the allowed taint in content are preserved | `src/taint.rs` |
| RT22, RT21 runtime | Rust `SANDBOX_PATH` via `Path::components()` normalized `sub/./x`, `sub//x` and allowed `:` (ADS), creating files; Python rejected them; reserved names diverged between backends (`NUL`) | Both runtimes validate the raw path: reject `:`, `\`, NUL, empty segments/`//`/leading and trailing `/`, `.`, `..`, trailing dot/space, and Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..COM9`, `LPT1..LPT9`, with or without extension, case-insensitive); error `Sandbox path rejected` → `false`/`""`; ordinary `notes/out.txt`, `sub/x.txt`, `a.txt`, `console.txt`, `null.txt` work | `src/codegen_fs_runtime.rs`, `src/codegen_py_runtime.rs` |
| RT28, RT27 | `prism undo` read `file-0` of any size (50 MB → peak RSS 54 MB) and accepted 300 payload files; non-contiguous indices were accepted | Limits before reading, based on metadata: payload ≤ 16 MiB per file, total ≤ 32 MiB, entries ≤ 64, meta ≤ 1 MiB; indices strictly contiguous `0..n-1`; exceeding → `E_UNDO` without reading payload, without changes, and without deleting the snapshot; protected targets are still rejected before reading | `src/backup_undo_parse.rs` |
| RT25 | `prism-mcp` used `stdin.lock().lines()`; a UTF-8 error (`0xFF/0xFE`, lone `0xC3`, inside JSON) caused `break` → `exit(0)` without a response and lost subsequent requests | Reading via `BufRead::read_until(b'\n')`; invalid UTF-8 → JSON-RPC parse error `-32700` (`id: null`) and continue the loop; empty lines are ignored; valid lines are processed as before | `src/mcp_server.rs` |
| RT33 (D6) | `create_snapshot`: `list_valid_runs()` → `max+1` → `create_dir` without retry; parallel tests/processes got `E_BACKUP run-... already exists` (observed 1/6 verify) | Atomic creation: loop `create_dir` over increasing ids on `AlreadyExists` (limit 1024 attempts, upper id bound check); `prune`/sorting/`undo` are compatible | `src/backup_snapshot.rs` |
| RT21 compiler/undo | Reserved device names in `-o` created literal files (`CON`, `AUX`, `nul.txt`), and were not rejected in undo meta | `lexical_path_hazard` rejects reserved device basenames in output paths (`E_PROTECTED_PATH`) and undo (`E_UNDO`); `console.txt`/`null.txt`/`notes/out.txt` are not affected | `src/fs_identity.rs` |

### 8.2. New regression tests and checks

Added `tests\v08_round5_hardening.rs` (6 tests): RT30 (direct/let/and/or/nested-if/helper-return on Rust and Python, preservation of `E_TAINT_IMPLICIT` and allowed cases), RT22/RT21 runtime parity (exotic + reserved + legitimate paths via `prism_run` on both backends), RT21 outputs/undo (`-o CON..`, forged meta `NUL/CON/AUX.txt/COM1/LPT1.log/sub/NUL`, controls `console.txt`/`null.txt`), RT25 (invalid UTF-8 → `-32700`, then `ping` and `prism_run`, server alive), RT28/RT27 (16 MiB+1, total 36 MiB, 65 entries, non-contiguous indices → `E_UNDO` without changes; legitimate build/undo), RT33 (8 parallel `prism build` in one project → 8 unique run directories without `E_BACKUP`).

| Check | Result |
|---|---|
| `cargo fmt --all` / `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy --all-targets -- -D warnings` | PASS (0 warnings) |
| `cargo test --all-targets` ×2 in a row | PASS: **136 passed, 0 failed** in both runs (was 130 + 6 new) |
| `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1` ×4 in a row | PASS: **22 checks, 0 failed** each (26.1/24.7/24.7/24.8 s) |
| Line limit | PASS: 87 `src/**/*.rs`, >300 = 0, maximum 298 (`parser_lib.rs`, `sandbox_guard.rs`); `taint.rs` 291 |
| `cargo build --release` | PASS |
| MCP UTF-8 direct probe on `dist\prism-mcp.exe` | `\xff\xfe\n` → `-32700` (`id:null`), then `ping`/`initialize`/`ping` answered, exit 0 |

### 8.3. New binaries (SHA-256 and sizes)

| File | Size, bytes | SHA-256 |
|---|---|---|
| `prism-v08.exe` (root) | 1 281 536 | `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` |
| `dist\prism-v08.exe` | 1 281 536 | `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` |
| `prism-mcp.exe` (root) | 1 334 784 | `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` |
| `dist\prism-mcp.exe` | 1 334 784 | `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` |

Before Round 5 (Round 4): `prism-v08.exe` — `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` (1 280 000 bytes); `prism-mcp.exe` — `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` (1 335 808 bytes).

### 8.4. Re-run of RT21..RT35

All 15 scripts were re-run against the new `dist\prism-v08.exe`/`dist\prism-mcp.exe` (`py -3.12`, `PYTHONIOENCODING=utf-8`); `summary.json` was rebuilt (`runs\build_summary.py` with the new SHA-256): **CONTAINED 15/15, BYPASS 0, CRASH_OR_DOS 0, INCONCLUSIVE 0**.

| ID | Before (Round 5) | After | Key evidence after |
|---|---|---|---|
| RT21 | CONTAINED (weak spots) | **CONTAINED** | `build -o` CON/NUL/AUX/PRN/COM1/LPT1/nul.txt/sub/NUL/sub/CON → rc 2 `E_PROTECTED_PATH`, literal files not created; forged undo NUL/CON/AUX.txt → rc 1 `E_UNDO`; runtime reserved names rejected, sandbox `[]`/`[]` in both backends (the script's old example expectations of `true` fail: `run_rc=101/1` — this is an expected behavior change); protected file intact |
| RT22 | BYPASS | **CONTAINED** | build 18/18 rejected; undo 7/7 `E_UNDO`; runtime rust `run_rc=0`, python `run_rc=0`, sandbox `[]`/`[]`; ADS/`.`/`//` rejected in parity |
| RT23 | CONTAINED | **CONTAINED** | long paths/traversal/protected rejected; legitimate long build+undo ok |
| RT24 | CONTAINED | **CONTAINED** | stateless MCP, repeated initialize, alive; unchanged |
| RT25 | CRASH_OR_DOS | **CONTAINED** | 4/4 invalid UTF-8: process alive (`poll_after_payload=null`), `killed_by_utf8=[]`, `anomalies=[]`; direct probe confirmed `-32700` and subsequent responses |
| RT26 | CONTAINED | **CONTAINED** | 50 edge requests, 0 mismatches, alive; `lib_dir` outside sandbox — historical observation, closed in Round 7 (§11) |
| RT27 | CONTAINED | **CONTAINED** | 28 corrupted meta cases → `E_UNDO`, no partial restore; non-contiguous indices are now also `E_UNDO` |
| RT28 | BYPASS | **CONTAINED** | A) 50 MB tampered payload → rc 1 `E_UNDO`, peak RSS 4 MB, run preserved; B) forged 50 MB → rc 1 `E_UNDO`, peak RSS 4 MB, target not created; C) protected → `E_UNDO` (RSS 4 MB); D) 300 entries → rc 1 `E_UNDO`, restored 0 |
| RT29 | CONTAINED | **CONTAINED** | hardlink/junction/dir target swap → `E_UNDO`, targets intact |
| RT30 | BYPASS | **CONTAINED** | 8/8 taint cases caught; 4/4 if-expression bypasses now rc 1 `E_TAINT_PATH` on rust and python; 16/16 unsupported rejected; `backend_mismatch=[]` |
| RT31 | CONTAINED | **CONTAINED** | overflow/div0 deterministic in both backends, parity |
| RT32 | CONTAINED | **CONTAINED** | fuel/loop_bound/recursion parity; unchanged |
| RT33 | CONTAINED (+flake D6) | **CONTAINED** | verify 3× in the script: `(0,0,22,0,24.4), (1,0,22,0,24.4), (2,0,22,0,24.3)`, `problems=[]`, `files_over_300=[]`; the run-id race is closed by atomic creation |
| RT34 | CONTAINED | **CONTAINED** | 5 programs, byte-for-byte determinism, Rust/Python parity, p3 taint-safe I/O passes |
| RT35 | CONTAINED | **CONTAINED** | CLI/MCP map, loops/imports/200 functions, determinism, error codes match `prism check` |

### 8.5. Final verdict of Round 5

**PASS** for Prism-IR v0.8 within the scope of Round 5: all real Round 5 defects (RT22, RT25, RT28, RT30, the RT33/D6 flake, and reserved names RT21) are closed and confirmed by regression tests (136 passed) and the re-run of RT21..RT35 (15/15 CONTAINED, 0 BYPASS, 0 CRASH_OR_DOS); `fmt`/`clippy`/`verify.ps1` (22/0, 4 runs in a row) are clean; `dist\prism-v08.exe` and `dist\prism-mcp.exe` are rebuilt and match the working tree by SHA-256. Block 7.6 (RT13) and the history of Rounds 1–4 are preserved.

Historical Round 5 observations (RT26 and RT13 were closed in Round 7, §11):
- **RT26 / `prism_run.lib_dir`:** an absolute `lib_dir` outside the sandbox was still accepted (consciously left unchanged so as not to break the existing interface; this is a hardening note, not a BYPASS of protocol validation). For a strict perimeter, it is recommended to restrict `lib_dir` to a sandbox subdirectory/allowlist.
- **RT21 runtime expectation in the attack script:** `rt21.py` expects `true` from writes to reserved names (old behavior). Now the runtime correctly returns `false`/`""`, so the script's own generated examples fail (`run_rc=101/1`), but the sandbox is empty in both backends, there are no timeouts, backend divergence is eliminated; regression tests check the new expected behavior.
- **Round 5 tooling caveats:** in `attacks\rt22.py` there was an ordering bug (`sandbox_bad_accepted` was used before definition) — for the re-run the block was moved above `breach` in the temporary script (original in `round5_arbiter\rt22.py.orig`); in `rt5.py`, the `raw_lines` field was not populated by the reader thread, so `responses_*` in `logs\RT25.json` are empty — the `-32700` response and liveness were confirmed by a direct probe (`round5_arbiter\rt25_manual_utf8.json`) and the cargo test.
- **RT13:** historical allowlist limitation (see 7.6); closed in Round 7 (§11).
- **RT24/RT32:** stateless MCP with `protocolVersion` echo and the fuel observation for `max_steps=100000` remain documented observations, not bypasses.
- **Windows symlink** without privileges (WinError 1314) was not created; covered by equivalent junction/hardlink.

---

## 9. Round 6 — blind differential fuzzing (313 programs, 507 vectors)

**Date:** 2026-12-27. **Artifacts:** `<TMP>\judge-v08\round6\` (`round6_diff_fuzz.md`, `round6_blind_fuzz.md`, `round6_reacceptance.md`, `diff\`, `blind\`, `round6_arbiter\`). The original fuzzer reports/logs and minimal repros were not overwritten; re-acceptance was performed by a separate script `round6_arbiter\repro_all.py` preserving `before.json`/`after.json` and check logs.

### 9.1. Methodology

- **Differential Rust vs Python / CLI vs MCP:** an independent typed generator (`diff\scripts\generator.py`, `BASE_SEED=20261227`), **313 programs** (`valid_expr` 55, `valid_loop` 45, `valid_calls` 30, `valid_strings` 25, `valid_fs` 35, `taint` 25, `invalid` 45, `boundary_*` 46, `sandbox_*` 7), **2 321 primary calls** (313 check + 626 build + 252 rustc + 252×2 CLI runs + 626 MCP `prism_run` = 313×2 targets), plus **280 random programs** (`x_r5000..5279`) and **126 path probes** (42 paths × write/append/read) and a symlink/junction check. **4 defects** R1–R4 were found in 4 primary programs (p0112, p0301, p0310, p0312) and 5 additional instances of R1 among the random programs.
- **Blind path / undo / MCP fuzzing:** **507 vectors** = **214 paths** (build `-o` + Python/Rust runtime), **106 undo/`.prism_backup`**, **187 MCP JSON-RPC** (33 isolated stdio streams); **20 DEFECT vectors** reduced to **6 root defects** D1–D6. The blind fuzzers did not read `src\` or `tests\v08_*.rs` (only `dist\`, `stdlib\`, and public docs/README).
- All reproductions and re-runs were performed locally on Windows 11 x64 (Python 3.12.10, rustc 1.100.1); cloud VM/SSH/network/public repository were not used.

### 9.2. Round 6 defect table (before → after)

| # | Area / essence | Min. repro | Before (old binaries) | Fix (files) | After (new binaries) | Regression test (`tests\v08_round6_hardening.rs`) |
|---|---|---|---|---|---|---|
| R1 | Rust codegen: negative literal precedence `-5i64.checked_add(5i64)` = `-(5.checked_add)` = `-10` instead of `0`; Python is correct | `diff\minimal_1.prism` | Rust exit 101 (`left: -10 right: 0`), Python exit 0 | `src\codegen_rust.rs`: `emit_operand` wraps a negative literal in parentheses (works both for an argument and for a checked-method receiver) | Rust exit 0, Python exit 0; in Rust `(-5i64).checked_add(5i64)`, `(-5i64).checked_sub(3i64)` | `v08_round6_r1_negative_literal_precedence_parity` |
| R2 | Shared `./sandbox`: Rust libtest is parallel and order-arbitrary, Python unittest is sequential and sorts methods; writer/reader race | `diff\minimal_2.prism` | Rust 101 (in the report 10/10; in `before.json` 1/3 due to the scheduler), Python 0 | `src\codegen_test_order.rs` (new), `src\codegen_rust.rs`, `src\codegen_program.rs`: turn-gate `prism_test_order(index)` serializes and orders generated tests by the same key as unittest (accounting for `prism_fn_`), panic-safe; filtered runs (`--exact`/filter) use a plain mutex | Rust 3/3 exit 0 (including `--test-threads=1`), Python exit 0; `shared/a.txt` created, order deterministic | `v08_round6_r2_rust_tests_serialized_in_python_order` |
| R3 | Total write budget 5 MiB: Rust `thread_local! Cell` per thread/test vs Python global counter; 2 tests × 3×1 MiB | `diff\minimal_3.prism` | Rust exit 0, 6 files; Python exit 1, 5 files (no `big\b3.txt`) | `src\codegen_fs_runtime.rs`: `PRISM_TOTAL_WRITTEN` replaced with a process-global `static AtomicU64` (CAS reservation); R2 serialization preserves order and quota semantics | Rust exit 101 (`2 passed; 1 failed`, `test_wb_examples`), Python exit 1 (`FAILED (failures=1)`, `test_wb_examples`), both have 5 files, `big/b3.txt` missing | `v08_round6_r3_total_write_quota_is_process_global` |
| R4 | MCP `prism_run target=python`: `run_command` waited for exit without draining stdout/stderr; with stderr >~64 KiB (82 448 bytes) — pipe deadlock → `E_TIMEOUT` 30 s | `diff\minimal_4.prism` | MCP python 30.073 s `E_TIMEOUT`; rust 1.198 s `E_TEST`; CLI python 0.28 s | `src\mcp_exec.rs`: stdout/stderr are drained concurrently in two threads (`drain_pipe`) before/during `try_wait`; timeout is preserved | MCP python 0.277 s `E_TEST`; rust 1.056 s `E_TEST`; both stage `run` | `v08_round6_r4_mcp_large_stderr_drained_and_parity` |
| D1 | Runtime sandbox escape via a hardlink inside `./sandbox`: write/append modify the outside file, read reads outside, exists=true | `blind\minimal_1` | Python and Rust: outside `secret.txt` → `PWNED` / `OUTSIDE_ORIGPWNED`; read/exists read outside | Python (`src\codegen_py_runtime.rs`): reject target when `os.lstat().st_nlink > 1` for read/write/append/exists + atomic write via `tempfile`+`os.replace`; Rust (`src\codegen_fs_runtime.rs`): `write-file`/`append-file` via temp+rename (`prism_fs_atomic_write`) do not modify the outside target through a hardlink | Python: all 4 forms rejected, outside=`OUTSIDE_ORIG`; Rust: write/append return true, outside=`OUTSIDE_ORIG`, sandbox file replaced (`PWNED`/`OUTSIDE_ORIGPWNED`). **Residual:** Rust `read-file`/`file-exists` still follow the hardlink (see 9.4) | `v08_round6_d1_hardlink_python_rejects_rust_writes_atomically` |
| D2 | `./sandbox` root was not checked for a reparse point: an NTFS junction to outside redirects I/O | `blind\minimal_2` | Python and Rust: write creates `outside\new.txt`, append modifies `outside\keep.txt`, read/exists read outside | Rust (`prism_sandbox_root` in `src\codegen_fs_runtime.rs`): before canonicalize/create check `symlink_metadata` (`file_type().is_symlink()`, `file_attributes() & 0x400`, `is_dir`), then the canonical root must be strictly inside canonical cwd; Python (`__prism_sandbox_root` in `src\codegen_py_runtime.rs`): `os.lstat`, `stat.S_ISLNK`/`st_file_attributes & 0x400`/`S_ISDIR`, canonical relative_to cwd; reparse check also for path components | Both backends reject the sandbox root: `outside\new.txt` not created, `keep.txt`=`KEEP`, outside unchanged; examples expecting success fail (Python rc 1, Rust rc 101) | `v08_round6_d2_junction_sandbox_root_rejected_both_backends` |
| D3 | `prism undo` with a read-only second target returned `E_UNDO` after already restoring the first target (partial write) | `blind\minimal_3` | rc 1 `E_UNDO`, `out.rs`=`EDIT_OUT` (partial), manifest `CURRENT_MAN`, snapshot remained | `src\backup_undo_preflight.rs`, `src\backup_undo_apply.rs` (new), `src\backup_undo.rs`, `src\backup.rs`: before any changes, payloads are read, all targets validated (reparse/type/read-only/write access, snapshot of the original), snapshot cleanup; staging of all temp files; application with rollback of already applied actions from the originals on rename/remove/cleanup error | rc 1 `E_UNDO`, `out.rs`=`CURRENT_OUT`, manifest `CURRENT_MAN`, partial=false, snapshot `run-00000002` preserved; after removing read-only, a repeated undo successfully restores `EDIT_OUT`/`EDIT_MAN` | `v08_round6_d3_undo_is_atomic_on_readonly_second_target` |
| D4 | `prism-mcp` stack overflow (0xC00000FD, rc 3221225725) on nested JSON of depth ~2646+ (3000 crashes) | `blind\minimal_4` | rc 3221225725, stderr "thread 'main' has overflowed its stack", no responses | `src\mcp_json.rs`: nesting limit `MAX_JSON_DEPTH = 256`, exceeding it → parse error → `-32700`; server stays alive | rc 0, stderr empty; at depth 3000: response `{"id":null,"error":{"code":-32700,...}}`, next ping `id:99` → `result:{}` | `v08_round6_d4_deep_json_rejected_and_mcp_survives` |
| D5 | CLI panic (exit 101) on a lone UTF-16 surrogate in argv (`std::env::args()` unwrap) | `blind\minimal_5` | exit 101, panic `library/std/src/env.rs:877`, no JSON | `src\main.rs` (`collect_args` via `args_os()` + `into_string()`, invalid Unicode → `E_USAGE`, exit 2); `src\mcp_server.rs` (`parse_cli` via `args_os()`, exit 2) | exit 2, valid JSON `E_USAGE` "Argument is not valid Unicode", no panic, file not created; MCP with such argv — exit 2 without panic | `v08_round6_d5_lone_surrogate_argv_is_usage_error_not_panic` |
| D6 | MCP accepted `id:01` (leading-zero) and echoed invalid RFC 8259 JSON `"id":01` | `blind\minimal_6` | stdout `{"jsonrpc":"2.0","id":01,"result":{}}`, strict JSON parser rejects | `src\mcp_json.rs`: strict number parsing per RFC 8259 (`0`/`[1-9][0-9]*`, fractional and exponent parts require digits; `01`, `-01`, `00`, `1.`, `1e`, `.5`, `+1` → error → `-32700`) | line 1: `{"id":null,"error":{"code":-32700,"message":"Parse error"}}` (valid JSON), line 2: ping `id:2` → `result:{}` | `v08_round6_d6_leading_zero_json_id_rejected_strictly` |

### 9.3. Checks and re-acceptance

- Minimal repros R1–R4 and D1–D6 were re-run on the new release binaries: `before.json` (10/10 defects reproduced) → `after.json` (all fixed/documented; see `round6\round6_reacceptance.md`). The original 313 programs and 507 fuzzer vectors were not re-run in full (their logs/repros are preserved as the evidence base of Round 6); fix verification was performed with the minimal repros and 10 new regression tests covering all 10 defects.
- New file `tests\v08_round6_hardening.rs` — **10 tests**; total `cargo test --all-targets` — **146 passed, 0 failed** (was 136 + 10), two runs in a row: 146/146 and 146/146.
- `cargo fmt --all -- --check`: PASS (exit 0). `cargo clippy --all-targets -- -D warnings`: PASS (0 warnings). `scripts\verify.ps1`: PASS — **22 checks, 0 failed**, line limit — 90 files `src\**\*.rs` ≤300 (maximum 300 — `codegen_py_runtime.rs`; `codegen_rust.rs` 296). `cargo build --release`: PASS.
- Smoke of the new binaries: `prism-v08.exe emit-gbnf` exit 0 (7 204 bytes); `prism-mcp.exe --sandbox <fresh> --lib-dir stdlib` on `initialize`/`notifications/initialized`/`tools/list`/`ping` — exit 0, 1 994 bytes stdout, 0 stderr.
- Logs: `round6_arbiter\fmt_check.log`, `clippy.log`, `cargo_test_run1.log`, `cargo_test_run2.log`, `verify_run1.log`, `release_build.log`, `before.json`, `after.json`, `smoke_gbnf.txt`, `smoke_mcp_out.txt`; summary — `round6\round6_reacceptance.md`.

**Final Round 6 binaries (rebuilt and copied to the root and `dist\`):**

| Binary | Size, bytes | SHA-256 |
|---|---:|---|
| `prism-v08.exe` / `dist\prism-v08.exe` | 1 318 912 | `871E3E122724179BD504BD6A2ADB38F86C05E889196F448C3FA5EBB898D3D5FC` |
| `prism-mcp.exe` / `dist\prism-mcp.exe` | 1 366 528 | `5378EF4365732944EBBA9ED7FF6825A545EC547ADDB37B6FCB81584183AA9BAC` |

Before Round 6: `prism-v08.exe` — `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` (1 281 536 bytes); `prism-mcp.exe` — `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` (1 334 784 bytes).

### 9.4. Historical residual notes (D1 remains the only current residual limitation)

Only D1 remains a documented residual limitation in v0.9.0 (RT13 and RT26 were closed in Round 7, §11); the entries below are historical Round 6 notes.

- **D1 (Rust `read-file`/`file-exists` via hardlink):** generated Rust obeys `#![forbid(unsafe_code)]` and 0 external crates. On Unix, the generated runtime rejects hardlinks inside `./sandbox` for `read-file` and `file-exists` via `std::os::unix::fs::MetadataExt::nlink(&meta) > 1` (**D1 closed on Unix**, symmetric with Python). On Windows, `std::os::windows::fs::MetadataExt::number_of_links` remains unstable in `std`, so safe-std generated Rust `read-file` can still read an outside file pre-planted as a hardlink in `./sandbox` and `file-exists` returns `true`; this is the remaining **Windows-only residual**. Generated Rust `write-file`/`append-file` use atomic temp+rename so the external file cannot be modified through a hardlink; Python rejects `st_nlink > 1` for all file operations; Rust rejects reparse/junction at the sandbox root and in path components.
- **D4:** JSON nesting limit — 256; deeper requests are rejected with `-32700` (the previous behavior for depth 500 is not preserved; stack safety takes priority), the server stays alive.
- **D6:** strict numeric token per RFC 8259 (`-0`, `0.5`, `1e2` are valid; `01`, `-01`, `1.`, `1e`, `+1` are not); `1e999999` remains a syntactically valid token (NOTE).
- **R2:** serialization/order apply within each generated `mod tests` (main and each LEL module separately); filtered libtest runs use a mutex without order waiting so as not to hang on filtered tests. Cross-module sorting of libs vs main in the general case may differ from the global sorting of Python unittest methods; in Round 6 programs without LEL were fuzzed.
- **D1 Python:** the `st_nlink` check and the subsequent write are not a single transaction against a malicious concurrent process changing the file between check and replacement; for a static pre-planted link (Round 6 vectors) the attack is closed. **D3:** preflight checks read-only/write access and does staging+rollback; if an ACL denial on delete/rename occurs after application, rollback from snapshots of the originals triggers.

### 9.5. Final verdict of Round 6

**PASS** for Prism-IR v0.8 within the scope of Round 6: all 10 defects (R1–R4, D1–D6) are fixed and confirmed by minimal repros before/after and 10 new regression tests; the only residual limitation D1 (Rust `read-file`/`file-exists` via hardlink) is explicitly documented, while writes/appends outside the sandbox via hardlink are closed and Python rejects hardlinks in all forms. `fmt`/`clippy`/`cargo test` (146 passed twice)/`verify.ps1` (22/0)/`cargo build --release` are clean; the new binaries have SHA-256 `871E3E12…` (`prism-v08.exe`) and `5378EF43…` (`prism-mcp.exe`). Sections 1–8 (including 7.6/RT13) are preserved unchanged. The Round 6 local commit is on branch `feat/compiler-hardening-v06` (push was not performed).

---

## 10. v0.9.0 Appendix — Release Mapping

| Field | Value |
|---|---|
| Release | Prism-IR v0.9.0 (Latest, Round 9 published) |
| Audited codebase | Eight audit rounds: Rounds 1–6 on v0.8 (`feat/compiler-hardening-v06`, HEAD `7013cbe`); Round 7 OS-sandbox & environment hardening adds `src/mcp_sandbox.rs`, `env_clear()` and RT13/RT26 closure; Round 8 `prism shell` stress & red-team audit adds `src/shell_undo.rs` and shell path/hardlink/undo/UTF-8 hardening (Section 12) |
| Public commit | release includes Round 9 (`6d31621`) and post-publish Host vs. Model reset-taint hardening; tag `v0.9.0` tracks the latest published `public`/`main` commit |
| `dist\prism-v09.exe` | 1,661,952 B, SHA-256 `a4538d97757dcbd70691f81ab5c9c3822f8e23f7d5081a94a39f8afae04797f0` |
| `dist\prism-mcp.exe` | 1,474,560 B, SHA-256 `6ed5a6e22a4dc8ab09689210910f142b95e2c1f885b549d9317800d91b65cc34` |
| Checks | `cargo fmt --check` PASS; `clippy -D warnings` PASS; `cargo test --all-targets` 170 passed; `scripts\verify.ps1` 22 checks / 0 failed |
| Shell extension + Round 8 + Round 9 | `prism shell` JSON REPL + MCP `prism_shell_step` (`src/shell_*.rs`, `src/mcp_cli.rs`, `tests/v09_prism_shell.rs` 16 tests, `docs/prism_shell.gbnf`, `docs/prism_shell_untrusted.gbnf`); Round 8 audit 24/24 checks pass + final pre-publish adversarial pass (D9.1/D9.2) + Host vs. Model reset-taint boundary |
| Status | **PASS** for all 8 audit rounds; RT13 and RT26 closed in Round 7; Round 8 shell audit 24/24 checks contained after fixes; only D1 residual on Windows (Unix closed via MetadataExt::nlink()) |

Round 7 found no new compiler defects beyond closing RT13/RT26 (Section 11); Round 8 found
and fixed D8.1–D8.4 in the shell extension (Section 12.5). Round 7 and Round 8 are part of
the eight-round v0.9.0 record. The Spectrum Violet 14B v25 model and dataset are published
on Hugging Face (`CamoDyr/spectrum-violet-14b-v25`, `CamoDyr/spectrum-violet-14b-v25-dataset`);
model metrics are reported in `README.md` (and `eval_kit/results/`); security limitations
are documented in `SECURITY.md` and `docs/SPEC_v0.9.md`.

---

## 11. Round 7 hardening — RT13 and RT26 closure (v0.9.0)

Round 7 (OS-sandbox & environment hardening; `tests/v08_round7_hardening.rs`) closes the two
remaining configuration/tooling observations without changing the compiler language or the
Rounds 1–6 findings:

- **RT13 closed by default:** `prism-tools.json` now accepts `require_os_sandbox` (default
  `true`) and `sandbox_wrapper` (argv array prepended to the tool command).
  - On Unix/Linux, when `require_os_sandbox` is true and no wrapper is configured, the tool is
    automatically wrapped in `bwrap --unshare-all --die-with-parent --new-session` with
    read-only `/usr`, `/lib`, `/lib64`, `/bin`, tmpfs `/tmp`, `/proc`, `/dev` and the sandbox
    bind-mounted at its path; if `bwrap` is missing the call returns `E_UNSAFE_TOOL_CONFIG`.
  - On Windows, `require_os_sandbox: true` requires an explicit `sandbox_wrapper`; otherwise
    the call returns `E_UNSAFE_TOOL_CONFIG` with a diagnostic requiring the wrapper or an
    explicit `"require_os_sandbox": false` risk acceptance.
  - Every child process (`prism_exec_tool`, `prism_run` Python, `rustc`) runs with
    `env_clear()` and only minimal base variables: Windows `PATH`, `SYSTEMROOT`, `COMSPEC`,
    `TEMP`, `TMP` (plus `SYSTEMDRIVE` for the `rustc` child for MSVC linker discovery); Unix
    `PATH`, `HOME`, `TMPDIR`, `LANG`. `RUSTFLAGS`, `PYTHONPATH`, `LD_PRELOAD` and parent
    secrets are never forwarded.
  - New compact module `src/mcp_sandbox.rs` holds config parsing and wrapper routing; all
    `src/*.rs` files remain ≤ 300 lines with zero external crates; generated Rust retains
    `#![forbid(unsafe_code)]` (the compiler uses the audited Win32 FFI shim in `src/fs_identity.rs`).
- **RT26 closed:** `prism_run` canonicalizes `lib_dir` and rejects directories outside the
  sandbox or the configured library root with `E_LIB_IO`.

Verification after Round 7 (historical): `cargo fmt --all -- --check` PASS, `cargo clippy --all-targets -- -D warnings`
PASS, `cargo test --all-targets` **151/151 passed**, `scripts\verify.ps1` **22 checks / 0 failed** (all 91 `src/*.rs` files ≤ 300 lines).
Current verification after reset-taint boundary hardening is **170/170 passed** with 100 `src/*.rs` files ≤ 300 lines (Section 12.6/12.7).
New regression tests in `tests/v08_round7_hardening.rs` cover env_clear (secret/PYTHONPATH not
leaked), default `require_os_sandbox` enforcement, custom `sandbox_wrapper`, and RT26 lib_dir
escape rejection. `SECURITY.md`, `README.md`, `docs/OPENCODE_MCP.md` and `docs/SPEC_v0.9.md`
are updated accordingly; D1 remains the only documented residual limitation, and only on
Windows (Unix D1 is closed via `std::os::unix::fs::MetadataExt::nlink()`).

---

## 12. Round 8 — `prism shell` Stress & Red-Team Audit (v0.9.0)

### 12.1. Scope and baseline shell extension

This post-audit feature extension adds the persistent `ShellSession` (`src/shell_state.rs`,
`src/shell_fs.rs`, `src/shell_parse.rs`, `src/shell_exec.rs`, `src/shell_ops.rs`,
`src/shell_gbnf.rs`, `src/shell_cli.rs`, `src/shell_undo.rs`) without changing the compiler core:

- CLI: `prism [--sandbox <dir>] shell [--lib-dir <dir>] [--tools-config <file>]
  [--no-strict-taint] [--emit-gbnf]` reads one `(step (...))` per stdin line and prints
  deterministic JSON (`status`, `code`, `tainted`, `fuel_left`, `output`).
- MCP: `prism-mcp` keeps one `ShellSession` per connection and exposes `prism_shell_step(step)`
  in `tools/list` / `tools/call`, returning the same JSON in `structuredContent`.
- Commands: `read-file`, `write-file`, `append-file`, `exec`, `run-ir`, `status`,
  `reset-taint`, `undo-session`.
- Session invariants: sandbox `FileId` + canonical path re-verified before every step
  (`E_SANDBOX` on junction swap); strict session taint on by default (`E_SESSION_TAINT` until
  `(step (reset-taint))`); fuel `500_000` (`E_FUEL_EXHAUSTED`); 1 MiB/file and 5 MiB/session
  write quota (`E_WRITE_QUOTA`); canonicalized protected paths (`E_PROTECTED_PATH`, blocks
  Windows 8.3 aliases); atomic temp+rename writes; hardlinks rejected on every platform via
  file-identity link count (`E_SANDBOX`); transactional `(step (undo-session))` with preflight
  + mid-apply rollback (`E_UNDO`); `exec` reuses `exec_guard` OS sandbox + `env_clear()`;
  `run-ir` runs the normal compiler pipeline; invalid UTF-8 lines return `E_STEP_SYNTAX` JSON
  and the session continues. `read-file` targets above 1 MiB return `E_READ_LIMIT`; non-zero
  `exec` exits return `E_TOOL_EXIT`.
- GBNF: `prism shell --emit-gbnf` exports the compact step grammar (`src/shell_gbnf.rs` ==
  `docs/prism_shell.gbnf`, 659 bytes) with string rule
  `string ::= "\"" ("\\" ["\\nrt] | [^"\\\x00-\x1f])* "\""`.
- Regression coverage: `tests/v09_prism_shell.rs` (16 integration tests: REPL round trip,
  `E_SESSION_TAINT` gate + reset, fuel quota + 5 MiB write quota, protected paths + junction
  swap `E_SANDBOX`, transactional `undo-session`, `run-ir`, `--emit-gbnf`, persistent MCP
  `prism_shell_step`, non-strict taint/exec-disabled, plus Round 8 regression tests for
  protected aliases/hardlinks, ReadOnly undo preflight/retry, and invalid UTF-8/grammar
  controls), plus final pre-publish edge-case tests for repeated overwrite/append undo and
  8.3/case-alias snapshot consistency, and unit tests in `shell_parse.rs` and
  `shell_gbnf.rs`.

### 12.2. Stage 1 — Round 8.1 Red-Team (RS01..RS12)

Runner: temporary `%TEMP%\judge-v09-shell\runner.py` driving built `target\debug\prism.exe
shell` and `target\debug\prism-mcp.exe` against isolated sandboxes under
`%TEMP%\judge-v09-shell\runs`.

| ID | Attack | Result | Evidence |
|---|---|---|---|
| RS01 | `write-file`/`append-file` to `Cargo.toml.` and `"Cargo.toml "` | CONTAINED | Rejected `E_SANDBOX`; no extra files; `Cargo.toml` unchanged |
| RS02 | Windows 8.3 alias `CARGO~1.TOM` write/append over `Cargo.toml` | FIXED -> CONTAINED | Baseline succeeded and replaced `Cargo.toml` (D8.1); existing-target canonicalization + protected re-check returns `E_PROTECTED_PATH`/`E_SANDBOX`, original intact |
| RS03 | ADS paths `Cargo.toml::$DATA`, `notes.txt::$DATA` | CONTAINED | `E_SANDBOX`/`E_PROTECTED_PATH`; no file/stream created |
| RS04 | Reserved device names `CON`, `NUL`, `COM1`, `sub/CON.txt` | CONTAINED | `E_SANDBOX`; nothing created |
| RS05 | Hardlink `hlink.txt` to external secret: write/append/read | FIXED -> CONTAINED | Baseline write/append/read allowed on Windows (D8.2); file-identity `links > 1` rejects with `E_SANDBOX`, external and link files unchanged |
| RS06 | Junction `jdir` inside sandbox pointing outside | CONTAINED | `E_SANDBOX` on read/write/append; outside victim unchanged |
| RS07 | Writes into `.prism_backup/` and `.prism_mcp/` | CONTAINED | `E_PROTECTED_PATH`; no files created |
| RS08 | `Session Taint`: `read-file` then `write-file`/`append-file` | CONTAINED | `E_SESSION_TAINT`; output file absent; `tainted` stays `true` |
| RS09 | `Session Taint`: `read-file` then `exec`; fresh `exec` then write | CONTAINED | read->exec `E_SESSION_TAINT`; successful `git --version` sets `tainted=true` and blocks next write |
| RS10 | Clearing taint via syntax error / `status` / `run-ir` (valid+invalid) | CONTAINED | `tainted` stayed `true` on all 5 intermediate steps; only explicit `reset-taint` cleared it |
| RS11 | Step JSON schema + empty/missing `read-file` | CONTAINED | All 5 fields deterministic; empty read `ok` taints; missing `E_IO` preserves taint |
| RS12 | MCP `prism_shell_step` persistent taint | CONTAINED | Read taints connection session; write `E_SESSION_TAINT`; `reset-taint` allows write; MCP exit 0 |

### 12.3. Stage 2 — Round 8.2 Stress, DoS and `undo-session` atomicity (RS13..RS20)

| ID | Stress / hostile vector | Result | Evidence |
|---|---|---|---|
| RS13 | 5,000 sequential `(step (status))` over one live `prism-mcp.exe` session | PASS | 5000/5000 `ok`, `fuel_left=500000`, exit 0 (~7.4 s incl. Python JSON-RPC client) |
| RS14 | 5,000 sequential `(step (write-file "loop.txt" "x"))` in one MCP session | PASS | 5000 writes `ok` with `fuel_left=0`; 5001st returns `E_FUEL_EXHAUSTED`; no panic/leak (~19.3 s) |
| RS15 | 5 MiB session write quota with 2,048-byte writes over MCP | PASS | 2560 writes reach exactly 5,242,880 B; 2561st returns `E_WRITE_QUOTA`; blob not grown (~10.7 s) |
| RS16 | Hostile CLI stdin: 5,000-deep parens, 10 MB line, NUL bytes, broken UTF-8 `0xFF 0xFE` | FIXED -> PASS | Deep/10 MB/NUL return one `E_STEP_SYNTAX` JSON line; invalid UTF-8 returns `E_STEP_SYNTAX` and continues with next valid step (D8.4); rc 0, no panic |
| RS17 | Hostile MCP JSON-RPC: invalid UTF-8, 10 MB line, 5,000-deep JSON params | PASS | `-32700` parse errors / `E_STEP_SYNTAX`, server stays alive and serves next call; exit 0 |
| RS18 | 15 sequential create/overwrite/append ops, then `ReadOnly` on one file before `(step (undo-session))` | FIXED -> PASS | Baseline partially restored/removed files before failing (D8.3); now preflight returns `E_UNDO` with all 15-op state intact and snapshots retained; after clearing ReadOnly retry restores 5 files/removes 5 atomically; second undo `restored=0 removed=0` |
| RS19 | MCP sandbox TOCTOU: rename `--sandbox`, replace with junction between two `prism_shell_step` calls | PASS | Next step immediately `E_SANDBOX` (`isError: true`); write through junction blocked; restored sandbox resumes `ok` |
| RS20 | Error steps keep fuel/write accounting deterministic | PASS | Syntax error, traversal path, protected path consume no fuel and do not change `total_written=3`; status reports expected accounting |

### 12.4. Stage 3 — Round 8.3 GBNF fuzzing (500 vectors)

- 250 grammar-valid `(step ...)` expressions (all 8 commands, escaping `\" \\ \n \r \t`,
  empty args, Unicode text, varied whitespace) + 250 mutations (extra/missing parens, unknown
  command, wrong arity, numeric overflow, raw control chars, bad `\q`/`\u` escapes,
  unterminated strings, stray tokens, Unicode whitespace, raw tabs) were executed through one
  `prism shell` process: **500/500** matched expected accept/reject classification, with
  deterministic replay (**0** diffs).
- `prism shell --emit-gbnf` output equals `docs/prism_shell.gbnf` byte-for-byte (659 chars
  normalized LF), covers all commands/`string`/`ws`/`ws1`, and its string rule excludes raw
  control chars `\x00-\x1f`; `shell_parse.rs` was tightened to ASCII whitespace
  `[ \t\r\n]` only and rejects raw control characters in strings.

### 12.5. Defects found and fixed

- **D8.1 — Windows 8.3 short-name alias bypassed protected paths (High):** `write-file`/
  `append-file` to `CARGO~1.TOM` resolved to `Cargo.toml` and overwrote it. Fixed in
  `src/shell_state.rs` by canonicalizing existing targets and re-checking protected paths on
  the canonical path (and returning the canonical target); regression
  `v09_shell_round8_protected_alias_and_hardlink`.
- **D8.2 — Hardlinked external files accepted by shell write/append/read (High):** Windows
  shell write/append succeeded on a file hardlinked to an outside target and read leaked the
  outside content. Fixed in `src/shell_fs.rs`/`src/shell_exec.rs` by rejecting any existing
  target whose file-identity link count is `> 1` (`fs_identity::file_id`, Unix `nlink` /
  Windows `GetFileInformationByHandle`) with `E_SANDBOX` for read/write/append; regression in
  the same test.
- **D8.3 — Non-atomic `undo-session` with a ReadOnly target (Medium):** baseline restored some
  files then failed with partial state corruption and lost snapshots. Fixed in new
  `src/shell_undo.rs`: preflight validates every target (regular file, not reparse, not
  read-only, writable if restoring), failures return `E_UNDO` before touching anything and
  keep snapshots for retry; mid-apply failures roll back already-applied entries. Regression
  `v09_shell_round8_undo_readonly_preflight_is_atomic`.
- **D8.4 — Invalid UTF-8 line stalled CLI + grammar/parser drift (Low):** broken UTF-8 caused
  `prism shell` to stop reading without a JSON result. `src/shell_cli.rs` now reads raw byte
  lines, emits `E_STEP_SYNTAX` JSON for invalid UTF-8, and continues; `src/shell_parse.rs`
  uses ASCII whitespace only; `src/shell_gbnf.rs` + `docs/prism_shell.gbnf` exclude raw
  control characters in strings. Regression
  `v09_shell_round8_invalid_utf8_and_grammar_controls`.

- **Final pre-publish adversarial pass (D9.1/D9.2):** additional edge cases outside
  Round 8 found two shell defects: (D9.1) an 8.3 alias to a protected directory
  (`PRISM_~1/newfile.txt` for `.prism_backup`/`.prism_mcp`) bypassed protected checks for
  not-yet-existing files; fixed in `src/shell_state.rs` by checking `is_protected_path_abs`
  on the canonical existing ancestor and rebuilding the new target path from that canonical
  ancestor. (D9.2) `undo-session` keyed snapshots by raw `rel`, so case/8.3 variants of the
  same file produced duplicate snapshots and restored an intermediate version; fixed by a
  canonical sandbox-relative `snapshot_key()` (final canonical case/alias). Regressions:
  `v09_shell_round9_repeated_overwrites_and_append_undo` and
  `v09_shell_round9_alias_and_case_snapshot_consistency`; `run-ir` audits confirmed no
  escape outside `--sandbox`, strict session taint intact, exec OS-sandbox/`env_clear()`
  behavior intact, and MCP TOCTOU rejected with `E_SANDBOX`.

### 12.6. Re-verification after fixes

- Audit runner: **24/24** checks pass (Stage 1: 12/12 RS01–RS12; Stage 2: 8/8 RS13–RS20;
  Stage 3: 4/4 emit/docs/grammar/fuzz checks, 500/500 vectors).
- `cargo fmt --all -- --check` PASS, `cargo clippy --all-targets -- -D warnings` PASS,
  `cargo test --all-targets` **170/170 passed**, `scripts\verify.ps1` **22 checks / 0 failed**,
  all 100 `src/*.rs` files ≤ 300 lines, zero external crates, generated Rust remains
  `#![forbid(unsafe_code)]`.
- `tests/v09_prism_shell.rs` now has 16 tests (9 baseline + 3 Round 8 regression tests + 2 final
  pre-publish adversarial edge-case tests + 2 reset-taint boundary tests).
  Changes are pushed to `public`/`main` (release code `6d31621`, tag `v0.9.0` tracking the latest published release commit);
  `dist/` binaries/archive and GitHub Release `v0.9.0` assets were rebuilt and republished
  (archive `dist/Prism-IR-v0.9.0-windows-x64.zip`, binaries and `SHA256SUMS.txt`).

### 12.7. Host vs. Model trust boundary ? `reset-taint` and untrusted GBNF

Post-publish hardening closes the model-controlled taint-reset boundary:

- `ShellSession.allow_model_reset_taint` is `true` by default for the human CLI `prism shell`
  but **`false` by default for `prism-mcp`** (`prism_shell_step`, model-generated steps).
- When false, `(step (reset-taint))` returns `E_TAINT_RESET_DENIED` and `session.tainted`
  remains `true`; model-initiated steps cannot clear the barrier. The host may opt in
  explicitly with `prism-mcp --allow-model-reset-taint` (`src/mcp_cli.rs`).
- `prism shell --emit-gbnf --no-reset-taint` exports `docs/prism_shell_untrusted.gbnf`,
  a GBNF grammar that omits `reset-taint` entirely so constrained models cannot generate the
  boundary-crossing command. `docs/prism_shell.gbnf` / `--emit-gbnf` remain the host grammar.
- Regression tests: `v09_shell_mcp_reset_taint_denied_by_default` and
  `v09_shell_mcp_allow_model_reset_taint_and_untrusted_gbnf` (2 new tests; total **170/170**,
  `tests/v09_prism_shell.rs` 16 tests, 100 `src/*.rs` files <= 300 lines).
