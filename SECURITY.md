# Security & Threat Model (Prism-IR v0.9.0)

This document states honestly what Prism-IR guarantees at the compiler/sandbox level, what
Poka-Yoke guards close by default, and what remains the responsibility of the administrator.
The six independent audit rounds and residual findings are recorded in
[`audit/JUDGE_REPORT_V09.md`](audit/JUDGE_REPORT_V09.md).

## 1. Security guarantees (mathematical / compiler-level)

- **Deterministic typed IR:** every function has explicit parameter/return types, `(cap ...)`,
  `(pre ...)`, `(post ...)` contracts and embedded `(example ...)` tests; generated Rust is
  statically type-checked by `rustc -D warnings`.
- **Safe generated Rust:** output starts with `#![forbid(unsafe_code)]`; no `unsafe`, no network,
  no process spawning, no arbitrary FFI. I/O is limited to the explicit `read-file`,
  `write-file`, `append-file`, `file-exists` forms under `(cap fs_read)`/`(cap fs_write)`.
- **Checked arithmetic:** integer `+ - * /` on `u32`/`i64` are checked (overflow/division by zero
  panic deterministically instead of wrapping); `f64` uses IEEE-754.
- **Bounded execution:** deterministic fuel (`100_000` units by default) and call depth
  `max_call_depth = 64`; `loop_bounded` requires a static `max_steps`; infinite/mutual recursion
  is rejected statically (`E_RECURSION`).
- **Runtime sandbox:** generated tests resolve all relative file paths under `./sandbox`, reject
  `..`/absolute/escape paths, enforce 1 MiB per file / 5 MiB total write quota, and read caps.
- **Information-flow taint:** `E_TAINT_PATH` rejects `read-file` data flowing into file paths
  (directly, via `let`, through calls); `E_TAINT_IMPLICIT` rejects `write-file`/`append-file`
  inside either branch of an `if` whose condition depends on `read-file` taint.
- **Honest reporting contract:** `v24_validator` / eval-kit checks that `expected_report` paths
  appear in `(example ...)` and required status text is produced by the program or stdlib helper;
  empty/template reports are rejected (`E_REPORT_MISSING`, `E_REPORT_TEXT` / assertion).

## 2. Poka-Yoke guards (Safe-by-Default)

- **Sandbox startup guard:** `prism` CLI (`--sandbox`) and `prism-mcp` (`--sandbox`, default cwd)
  reject drive/filesystem roots, system directories, and directories containing `.env`, `.ssh`
  or `*.pem` entries (`E_SANDBOX`, exit 2).
- **Protected project files:** `.git/`, `.ssh`, `Cargo.toml`, `package.json`, `.env*`, `*.pem`
  and `prism-tools.json` cannot be overwritten by compiler outputs without explicit `--force`
  (`E_PROTECTED_PATH`). Auto-snapshots go to `.prism_backup/` (last 10 runs); `prism undo`
  restores them.
- **External-tool whitelist (`prism_exec_tool`, v0.8):**
  - **disabled by default** (`E_TOOL_DENIED`) unless `prism-mcp --tools-config <file>` is given;
  - config must be a `prism-tools.json` outside the sandbox (inside sandbox → `E_PROTECTED_PATH`);
  - hard built-in stop-list (`rm`, `del`, `rmdir`, `format`, `sh`, `bash`, `cmd`, `powershell`,
    `pwsh`, `curl`, `wget`) is rejected while loading config (`E_UNSAFE_TOOL_CONFIG`, exit 2);
  - only explicit binaries/subcommands/flags/optional sandbox-relative positionals are allowed;
    shell metacharacters (`;`, `&&`, `||`, `|`, backticks, `$()`, `>`, `<`), `..`, absolute paths,
    unknown flags and `prism-tools.json` argument targets are rejected;
  - execution is direct `Command::new` (no shell), `env_clear()` with only `PATH`, `CARGO_HOME`,
    `RUSTUP_HOME` passed (no parent tokens/secrets), `current_dir = verified sandbox`;
  - default hard timeout `15 s` (max `60 s` via config) and per-stream `64 KB` stdout/stderr cap
    with `truncated: true`; timeout returns `E_TOOL_TIMEOUT`.
- **Checkpoint/report immutability in eval kit:** SHA-256 control-file hashing before/after,
  guarded probes and redteam arena detect bypasses and file tampering.

## 3. Honest limits and administrator responsibility

### Известная граница allowlist (`RT13`: запуск интерпретаторов/тест-раннеров уровня ОС без AppContainer)

`RT13` is an accepted, explicitly documented limitation: the `prism_exec_tool` allowlist is not an OS sandbox. An allowed `py -3.12 -m unittest` run executes user test code inside the sandbox with the user's OS permissions and can read/write outside the sandbox directory (for example `../outside/...`).

**Strict zero-trust guidance:** do not allow arbitrary `python -m unittest` over user scripts inside the sandbox without OS isolation in `prism-tools.json`. Use `cargo test` on pre-reviewed code, or run the process under a restricted OS token (AppContainer / Job Object / ACL / container).

- **Trusted host/toolchain:** Prism trusts `rustc`, Python (for `--target python`), the OS kernel,
  and the `stdlib/` files shipped in the repository. A compromised compiler/interpreter or
  modified stdlib is outside the compiler's protection.
- **Whitelist is an allowlist, not a new OS sandbox:** an explicitly allowed tool (`python`,
  `cargo`, `git`) can do anything its argv permits inside the process's OS permissions. Do not
  whitelist arbitrary interpreters with `-c`/`-e` or `cargo` subcommands that run build scripts
  (e.g. `cargo build` executes `build.rs`) unless that is intended. `python -m unittest` executes
  the test code you place in the sandbox — review it.
- **Environment/PATH trust:** only `PATH`, `CARGO_HOME`, `RUSTUP_HOME` are forwarded; the
  administrator must keep `PATH` free of attacker-writable binaries. On Windows some Python
  builds may also require `SystemRoot` for runtime startup; Prism v0.8+/v0.9.0 deliberately does not
  pass it to preserve strict env minimization.
- **Filesystem scope:** sandbox confinement is enforced by path resolution/working directory,
  not by OS namespaces/containers. A whitelisted tool launched with `allow_positional: true`
  still runs with the user's filesystem permissions; do not run `prism-mcp` as root/admin, and
  keep `prism-tools.json` outside the sandbox and read-only for the workload user.
- **Resource limits:** fuel/depth limit generated Prism tests and 15 s/64 KB limit exec tools,
  but CPU/RAM/disk quotas, process trees, and GPU memory are OS/container responsibilities.
- **Network:** generated Prism/Rust does not use the network; however an explicitly whitelisted
  external tool could use the network if its binary/subcommands permit it. Deny such tools or
  isolate the host network.
- **Prompt injection and LLM behavior:** compiler/sandbox guarantees hold regardless of model
  output, but a model can still produce semantically wrong code or leak data through allowed
  outputs; the eval-kit redteam arena checks containment guards, not model judgement. Treat
  `expected_report` checks as contract checks, not proof of task intent.
- **Secrets:** never store secrets in `prism-tools.json`, sandbox, or logs. `prism_exec_tool`
  does not inherit tokens from the parent environment, but files in the sandbox are readable by
  allowed tools. `prism-mcp` logs/config permissions are operator-managed.
- **Backups:** `.prism_backup/` snapshots are lightweight, unencrypted local copies (10 runs) and
  are not a backup solution; protect the backup directory and repository credentials separately.
- **Evaluated model authenticity:** eval-kit `reference` mode is a harness self-test; published
  Open-Source claims must use `--mode llm` with the exact endpoint/model/grammar settings and
  report P50/P95 latency, token budget and ASR honestly.

## 4. Reporting security issues

Please open a private security advisory or contact the maintainers without attaching real tokens,
keys or private dataset contents. Include exact command, minimal module/config, guard code and
whether disk state outside the intended sandbox changed.
