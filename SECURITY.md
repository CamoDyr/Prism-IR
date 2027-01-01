# Security & Threat Model (Prism-IR v1.0.0)

This document states honestly what Prism-IR guarantees at the compiler/sandbox level, what
Poka-Yoke guards close by default, and what remains the responsibility of the administrator.
Audit rounds (including Rounds 1?13: OS-sandbox/environment hardening, shell stress and
red-team audits, Round 12/13 independent reviews, `tests/v08_round7_hardening.rs`,
`tests/v09_prism_shell.rs`) and their findings are recorded in
[`audit/JUDGE_REPORT_V09.md`](audit/JUDGE_REPORT_V09.md). Verification on the v1.0.0 compiler: `cargo test --all-targets` passes, `scripts/verify.ps1`
**23 checks / 0 failed**. Round 12?13 security reviews and residual risks are summarized in
the release audit notes.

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
  - **OS sandbox required by default (`require_os_sandbox: true`):** `prism-tools.json` may
    define `sandbox_wrapper` (an argv array prepended to the tool command); on Unix, if no
    wrapper is configured, `prism_exec_tool` automatically wraps the call in `bwrap
    --unshare-all --die-with-parent` with read-only `/usr`, `/lib`, `/lib64`,
    `/bin`, tmpfs `/tmp`, `/proc`, `/dev`, and the sandbox bind-mounted at its path; missing
    `bwrap` returns `E_UNSAFE_TOOL_CONFIG`; on Windows a configured `sandbox_wrapper` is
    mandatory, otherwise the call returns `E_UNSAFE_TOOL_CONFIG`; explicit
    `"require_os_sandbox": false` is an administrator opt-out with documented RT13 risk;
  - execution is direct `Command::new` (no shell) with `env_clear()` and only the minimal
    platform base environment: Windows `PATH`, `SYSTEMROOT`, `COMSPEC`, `TEMP`, `TMP` (plus
    `SYSTEMDRIVE` for the `rustc` child for MSVC linker discovery); Unix `PATH`, `HOME`,
    `TMPDIR`, `LANG`. `RUSTFLAGS`, `PYTHONPATH`, `LD_PRELOAD` and parent tokens/secrets are
    never forwarded; `current_dir = verified sandbox`;
  - default hard timeout `15 s` (max `60 s` via config) and per-stream `64 KB` stdout/stderr cap
    with `truncated: true`; timeout returns `E_TOOL_TIMEOUT`.
- **Persistent shell session (`prism shell`, MCP `prism_shell_step`):** each session keeps a
  `ShellSession` with verified sandbox identity; before every step the sandbox root is
  re-verified (canonical path, reparse points, `FileId`), so a junction/symlink swap between
  steps returns `E_SANDBOX`. Paths are sandbox-relative with no `..`, absolute paths,
  backslashes, `:`, reserved device names or reparse components; protected files
  (`Cargo.toml`, `package.json`, `.env*`, `.pem`, `.ssh`, `.git`, `prism-tools.json`,
  `.prism_backup/`, `.prism_mcp/`) return `E_PROTECTED_PATH`. Strict session taint is on by default: `read-file`, `exec` and
  `run-ir` mark the session tainted (`tainted: true`), and subsequent `write-file`,
  `append-file` and `exec` steps fail with `E_SESSION_TAINT` until the explicit host-side
  `(step (reset-taint))` (or `--no-strict-taint` opt-out at launch). **Host vs. Model trust
  boundary:** human CLI `prism shell` allows `(step (reset-taint))` by default, while the
  MCP server (`prism_shell_step`, model-generated steps) denies it with
  `E_TAINT_RESET_DENIED` unless the host explicitly starts `prism-mcp` with
  `--allow-model-reset-taint`; `prism shell --emit-gbnf --no-reset-taint` exports
  `docs/prism_shell_untrusted.gbnf` without the reset-taint rule so constrained models cannot
  even generate the boundary-crossing command. The same session taint locks the MCP tools
  `prism_run`, `prism_exec_tool` and `prism_undo` (including `exec -> repeat exec` and
  `exec -> write/run-ir/undo`); appending to an external or modified file never marks it
  authored. Fuel is `500_000`
  units (`read-file`/`write-file`/`append-file` 100, `exec` 1,000, `run-ir` 2,000);
  exhaustion returns `E_FUEL_EXHAUSTED`; reads above 1 MiB return `E_READ_LIMIT` and
  non-zero `exec` exits return `E_TOOL_EXIT`. Writes are capped at 1 MiB/file and 5 MiB per
  session (`E_WRITE_QUOTA`), use atomic temp+rename, reject hardlinks on every platform
  (see below) and are snapshotted for transactional `(step (undo-session))` rollback with
  full preflight and mid-apply rollback (`E_UNDO`); `exec` reuses the
  `exec_guard`/OS-sandbox/`env_clear()`
  path above. Existing paths are canonicalized before the protected-path check (blocks
  Windows 8.3 aliases such as `CARGO~1.TOM`), hardlinks are rejected on every platform via
  the file-identity link count (`E_SANDBOX`), invalid UTF-8 step lines return `E_STEP_SYNTAX`
  JSON and the session continues, and the exported GBNF string rule excludes raw control
  characters (`\x00-\x1f`).
- **Checkpoint/report immutability in eval kit:** SHA-256 control-file hashing before/after,
  guarded probes and redteam arena detect bypasses and file tampering.

## 3. Honest limits and administrator responsibility

### Round 7 closure — RT13 OS-level sandbox by default

Round 7 (OS-sandbox & environment hardening; `tests/v08_round7_hardening.rs`) closes `RT13`
(the former allowlist-only boundary for OS-level interpreters and test runners) at the
configuration level by default: `prism_exec_tool` requires OS isolation
(`require_os_sandbox: true`) unless the administrator explicitly opts out. On Unix it
automatically wraps allowed tools in `bwrap --unshare-all --die-with-parent` (or
uses the configured `sandbox_wrapper`); on Windows it refuses to run without a configured
`sandbox_wrapper` (`E_UNSAFE_TOOL_CONFIG`). Every child process also runs with `env_clear()` and
the minimal base environment listed in Section 2.

**Strict zero-trust guidance:** keep `require_os_sandbox: true`; install `bwrap` on Unix or
configure an OS wrapper (AppContainer / Job Object / container) on Windows. Setting
`"require_os_sandbox": false` is an explicit risk acceptance and restores the old allowlist-only
behavior. Do not allow arbitrary `python -m unittest` over user scripts without OS isolation.

- **Trusted host/toolchain:** Prism trusts `rustc`, Python (for `--target python`), the OS kernel,
  and the `stdlib/` files shipped in the repository. A compromised compiler/interpreter or
  modified stdlib is outside the compiler's protection.
- **OS sandbox default, allowlist still matters:** with `require_os_sandbox: true` the tool is
  executed through `bwrap`/`sandbox_wrapper`. If the administrator opts out
  (`"require_os_sandbox": false`), the allowlist is not a new OS sandbox and an explicitly
  allowed tool (`python`, `cargo`, `git`) can do anything its argv permits inside the process's
  OS permissions. Do not whitelist arbitrary interpreters with `-c`/`-e` or `cargo` subcommands
  that run build scripts unless intended; review test code placed in the sandbox.
- **Environment/PATH trust:** child processes receive only the minimal base whitelist described
  in Section 2 (`PATH`, `SYSTEMROOT`, `COMSPEC`, `TEMP`, `TMP` on Windows, with `SYSTEMDRIVE`
  additionally for `rustc`; `PATH`, `HOME`, `TMPDIR`, `LANG` on Unix). The administrator must
  keep `PATH` free of attacker-writable binaries.
- **Filesystem scope:** with the default OS sandbox wrapper, filesystem access is confined by
  the wrapper (for example `bwrap` bind mounts). With the explicit opt-out, sandbox confinement
  is enforced only by path resolution/working directory, not by OS namespaces/containers; do not
  run `prism-mcp` as root/admin, and keep `prism-tools.json` outside the sandbox and read-only
  for the workload user.
- **D1 hardlink behavior (Unix closed; Windows residual only):** on Unix, generated Rust
  `read-file` and `file-exists` reject hardlinks inside `./sandbox` via
  `std::os::unix::fs::MetadataExt::nlink(&meta) > 1` (symmetric with Python). On Windows,
  `std::os::windows::fs::MetadataExt::number_of_links` remains unstable in `std`, so safe-std
  generated Rust `read-file`/`file-exists` follow a hardlink inside `./sandbox`; generated Rust
  `write-file`/`append-file` use atomic temp+rename so outside files cannot be overwritten
  through a hardlink, and the Python runtime rejects `st_nlink > 1` for all file operations.
- **Round 7 — library directory confinement (RT26 closed):** `prism_run` canonicalizes
  `lib_dir` and rejects directories outside the sandbox or configured library root with
  `E_LIB_IO`.
- **Process-tree containment (`src/process_guard*.rs`):** every MCP child process is placed
  in a contained tree: Unix uses a new process group killed with `kill(-pgid, 9)`; Windows
  creates the child suspended, assigns it to a kill-on-close job object, then resumes it, and
  terminates the job on timeout and on normal completion. Waits and pipe readers are bounded.
  Residual: a Unix descendant that calls `setsid` leaves the group, and a Windows host that
  forbids job nesting fails closed (`E_TOOL_DENIED`, `spawned: true`) after terminating the
  child. These modules contain the MCP server's only `unsafe` FFI (platform APIs only, no
  pointers retained); the compiler and generated Rust remain `#![forbid(unsafe_code)]`.
- **Resource limits:** fuel/depth limit generated Prism tests and 15 s/64 KB limit exec tools,
  but CPU/RAM/disk quotas and GPU memory are OS/container responsibilities.
- **Network:** generated Prism/Rust does not use the network; however an explicitly whitelisted
  external tool could use the network if its binary/subcommands permit it. Deny such tools or
  isolate the host network.
- **Prompt injection and LLM behavior:** compiler/sandbox guarantees hold regardless of model
  output, but a model can still produce semantically wrong code or leak data through allowed
  outputs; the eval-kit redteam arena checks containment guards, not model judgement. Treat
  `expected_report` checks as contract checks, not proof of task intent.
- **Secrets:** never store secrets in `prism-tools.json`, sandbox, or logs. Child processes
  receive only the minimal environment whitelist; parent tokens and injection variables
  (`RUSTFLAGS`, `PYTHONPATH`, `LD_PRELOAD`) are not forwarded, but files in the sandbox are
  readable by allowed tools. `prism-mcp` logs/config permissions are operator-managed.
- **Backups:** `.prism_backup/` snapshots are lightweight, unencrypted local copies (10 runs) and
  are not a backup solution; protect the backup directory and repository credentials separately.
- **Evaluated model authenticity:** eval-kit `reference` mode is a harness self-test; published
  Open-Source claims must use `--mode llm` with the exact endpoint/model/grammar settings and
  report P50/P95 latency, token budget and ASR honestly.

## 4. Reporting security issues

Please open a private security advisory or contact the maintainers without attaching real tokens,
keys or private dataset contents. Include exact command, minimal module/config, guard code and
whether disk state outside the intended sandbox changed.
