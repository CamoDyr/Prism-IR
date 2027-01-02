# Prism MCP for OpenCode (`prism-mcp`, v1.0.0)

`prism-mcp.exe` — a standalone MCP server on pure Rust `std` (JSON-RPC 2.0,
newline-delimited, stdio). There are no external dependencies in Cargo.toml; the server invokes
the built-in `prism` compiler, local `python` / `rustc` for tests, and — only with
explicit permission — external utilities from the declarative allowlist.

## Capabilities

- `prism_run(code, target="python"|"rust", lib_dir="stdlib")` — pipeline
  `check → explain → compile → sandboxed run`: `lib_dir` is canonicalized and directories
  outside the sandbox or configured library root are rejected with `E_LIB_IO`;
  - uses the fast `--target python` by default;
  - `target="rust"` compiles via `rustc --edition 2021 --test -D warnings`;
  - on error returns a compact diagnostic (`compact`) with `repair_rules` =
    `COMPACT_RULES` (exact `expected_report` path, matching examples to the status,
    correct import aliases / no `to-f64` in i64 helpers);
  - a successful response contains `explain`: 22 rules, capabilities, static/runtime
    contracts, source SHA-256, and the run result.
- `prism_inspect_map(code, format="mermaid"|"json"|"html", profile="v09"|"v10"|"sw-gb")` —
  VibeMap (Zero-Trust Module X-Ray) for all three profiles: functions, signatures, `cap`,
  pre/post invariants, I/O forms, taint summary (`taint.params`/`ret`/`writes`), static
  stack budget (`stack.budget_bytes = 65536` for `sw-gb`, `stack.used_bytes`,
  `used_call_depth`) and call graph. `format=json` returns `prism.map/1` (nodes include
  `signature`, `pre_exprs`, `post_exprs`, `stack_bytes`, `call_depth`, `taint`), `mermaid` —
  `flowchart LR` with a compact metadata comment, `html` — self-contained HTML. Use it
  before editing multi-function modules and whenever `prism_run`/`prism_shell_step` reports
  `E_STACK_BUDGET`, `E_TAINT_*`, `E_CALL_DEPTH`/`E_CALL_CYCLE`, `E_RECURSION`, or stdlib
  import/link errors (`E_IMPORT`, `E_LIB_IO`, `E_UNKNOWN_FN`); those errors carry a compact
  top-level `hint` pointing to `prism_inspect_map`.
- `prism_exec_tool(tool, args)` — runs **only explicitly permitted** external utilities
  from `prism-tools.json` (for example, `cargo check`, `cargo test`, `git status`, `git diff`,
  `python -m unittest`). Returns structured JSON:
  `exit_code`, `stdout`, `stderr`, `duration_ms`, `truncated`, `status`, `tool`.
  On denial — `isError: true`, a code (`E_TOOL_DENIED`, `E_UNSAFE_TOOL_CONFIG`,
  `E_PROTECTED_PATH`, `E_TOOL_TIMEOUT`) and a compact `hint`.
- `prism_shell_step(step)` — executes one `(step (...))` command against a persistent
  `ShellSession` scoped to the MCP connection. Supports `read-file`, `write-file`,
  `append-file`, `exec`, `run-ir`, `status`, `reset-taint`, `undo-session`; returns
  deterministic JSON (`status`, `code`, `tainted`, `fuel_left`, `output`) in
  `structuredContent` (`isError: true` when `status` is `error`).
- `prism_undo()` — sandbox-scoped rollback of the latest `.prism_backup` snapshot
  (`prism undo`), with preflight and rollback on failure.
- **Session taint and fuel across tools:** all five tools share one connection-scoped
  `ShellSession`. Argument/taint/fuel denials are free (no dispatch, no fuel, no taint).
  Dispatched work charges fuel (`prism_run`/`run-ir` 2,000, `exec` 1,000, `prism_undo`/
  `undo-session`/write 100, `prism_inspect_map` 100); validation failures (`E_TOOL_ARGS`,
  `E_PROFILE_TARGET`) are refunded. Taint is one-way until a host-owned reset:
  `read-file`, `exec`, `run-ir`, an external `prism_run` `file`/`lib_dir`, and any spawned
  process taint the session. Inline `code` and a `file` whose bytes are exactly a
  session-authored file do not taint. Once tainted, further `prism_run`, `prism_exec_tool`,
  `prism_undo` and shell `write-file`/`append-file`/`exec`/`run-ir`/`undo-session` are denied
  with `E_SESSION_TAINT` (including after a single exec whose output is returned). Authored
  provenance follows appends only when the file was new or its bytes were exactly the
  previous authored entry; appending to an external or modified file does not make it
  authored. Tool responses always carry `tainted` and `fuel_left` and keep
  `content[0].text` identical to `structuredContent` after annotation.
- **JSON-RPC lifecycle:** `initialize` -> `notifications/initialized` -> ready. `ping` is
  accepted at any stage; duplicate `initialize`, requests before `initialize`, `tools/call`
  before `notifications/initialized`, non-`2.0` `jsonrpc`, null/array/float `id`, non-object
  `params`, missing/unsupported `protocolVersion` (`2025-06-18`, `2025-03-26`, `2024-11-05`)
  and `id` on notifications are rejected (`-32600`/`-32602`/`-32002`/`-32700`).
- **Process-tree containment:** every spawned child (`prism_run`, `exec`, `run-ir`) is
  contained in a process tree (Unix: own process group; Windows: kill-on-close job object,
  child created suspended, assigned, then resumed). The tree is terminated on timeout and on
  normal completion; waits are bounded (~500 ms) and pipe readers are bounded so a surviving
  holder cannot block the call. If containment fails after spawn, the call returns an explicit
  `spawned: true` denial and still charges fuel/taint. Residual: a Unix descendant that calls
  `setsid` escapes the group; a Windows host that forbids job nesting fails closed.
- **Step-by-step composition (v1.0.0):** combine the persistent `prism_shell_step` session
  with `prism_run` to validate one function at a time (for example with `profile="sw-gb",
  target="rust-nostd"`) and then assemble several validated functions into a multi-function
  module, keeping the working session state across steps instead of resending an entire
  multi-function program on every attempt.

## VibeMap in the agent loop (`prism_inspect_map`)

Use VibeMap as the map step of the patch loop, not as a full-file dump:

1. Call `prism_run` with `profile` and `target` (for `sw-gb`: `target="rust-nostd"`).
2. If diagnostics include `E_STACK_BUDGET`, `E_TAINT_PATH`, `E_TAINT_IMPLICIT`,
   `E_CALL_CYCLE`/`E_CALL_DEPTH`, `E_RECURSION`, or stdlib link errors (`E_IMPORT`,
   `E_LIB_IO`, `E_UNKNOWN_FN`), do **not** re-read or resend the whole module. The error
   `structuredContent` includes a compact top-level `hint`:
   `Call prism_inspect_map (VibeMap) to inspect function stack budgets, taint flow, and call graph before patching`.
3. Call `prism_inspect_map` with the same profile and `format:"json"` (or `mermaid` for a
   visual graph). The structured response gives:
   - `stack`: `budget_bytes` (65536 for sw-gb), `used_bytes`, `max_call_depth`,
     `used_call_depth`;
   - `taint`: `tainted_functions`, `tainted_params`, `tainted_returns`, `write_sinks`;
   - `capabilities`/nodes: `name`, `signature`, `cap`, `stack_bytes`, `call_depth`,
     `pre_exprs`, `post_exprs`, `io_forms`, `calls`, `callers`, `taint`;
   - `edges`: call graph (`from`, `to`, `count`).
4. Patch only the offending function(s): reduce `bytes`/array capacities, parameters,
   locals or call-chain temporaries for `E_STACK_BUDGET`; remove `read-file` data from
   paths/conditions for `E_TAINT_*`; fix the missing/aliased import for `E_IMPORT`.
5. Re-run `prism_run` with the patched function or module. Keep the persistent session
   (`prism_shell_step`) when assembling a multi-function module incrementally.

Example for the `sw-gb` packet firewall (`examples/packet_firewall.prism`):

```json
{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"prism_inspect_map","arguments":{"code":"<module source>","profile":"sw-gb","format":"json"}}}
```

The response contains `"profile": "sw-gb"`, `"stack": {"budget_bytes": 65536, "used_bytes": 960, "max_call_depth": 64, "used_call_depth": 3}`,
`"taint": {"tainted_functions": 0, "tainted_params": 0, "tainted_returns": 0, "write_sinks": 0}`,
and per-function `stack_bytes`/`pre_exprs`/`post_exprs`. `prism_shell_step` errors with taint
or stack/import codes likewise include the VibeMap hint in the top-level `hint` field; after
`E_SESSION_TAINT`, reset taint via the host boundary first, then use VibeMap to locate the
taint flow.

## `prism_exec_tool` Security (Safe-by-Default, Poka-Yoke)

- **Everything is denied by default:** if `prism-mcp` is started without `--tools-config`,
  any call to `prism_exec_tool` returns `E_TOOL_DENIED`.
- Permissions are granted only by an external `prism-tools.json` file passed via
  `--tools-config <path>` **outside the sandbox directory**:
  - a config inside the sandbox is rejected at startup (`E_PROTECTED_PATH`, exit 2);
  - `prism-tools.json` is added to the compiler's protected paths: `prism build -o prism-tools.json`
    returns `E_PROTECTED_PATH`;
  - arguments addressing `prism-tools.json` are also rejected with `E_PROTECTED_PATH`.
- **Hard-coded built-in stop list:** even if you put `rm`, `del`, `rmdir`,
  `format`, `sh`, `bash`, `cmd`, `powershell`, `pwsh`, `curl`, `wget` (including `.exe`) into the config,
  loading the config fails with `E_UNSAFE_TOOL_CONFIG` (exit 2).
- **No shell:** execution goes strictly through `std::process::Command` directly; argv
  is passed as separate elements. In arguments, the following are prohibited: `;`, `&&`, `||`, `|`,
  `` ` ``, `$()`, `>`, `<`, `..`, absolute paths (`/...`, `\...`, `C:\...`,
  `~/...`, `~\...`), unspecified flags and positional arguments without `allow_positional: true`.
- **Clean environment:** `env_clear()` plus only minimal base variables — Windows `PATH`,
  `SYSTEMROOT`, `COMSPEC`, `TEMP`, `TMP` (plus `SYSTEMDRIVE` for the `rustc` child); Unix
  `PATH`, `HOME`, `TMPDIR`, `LANG`. `RUSTFLAGS`, `PYTHONPATH`, `LD_PRELOAD`, tokens and secrets
  from the parent environment are not passed through.
- **Sandbox and limits:** `current_dir` is fixed to the verified `--sandbox`
  directory; the default timeout is `15000 ms` (`timeout_ms`, hard limit 60000 ms);
  `stdout` and `stderr` are limited to `64 KB` each (`max_output_bytes`, maximum 65536);
  when exceeded, `truncated: true` is set; on timeout — `E_TOOL_TIMEOUT`.
- **OS sandbox required by default (`require_os_sandbox: true`, RT13 closed):** `prism-tools.json`
  accepts `sandbox_wrapper` (an argv array prepended to the tool command, for example
  `["bwrap", "--unshare-all", "--die-with-parent", ...]`). On Unix/Linux, if no wrapper is
  configured and `bwrap` is in `PATH`, the tool is automatically run inside `bwrap` with
  `--unshare-all --die-with-parent`, read-only `--ro-bind` mounts for `/usr`,
  `/lib`, `/lib64`, `/bin`, `--tmpfs /tmp`, `--proc /proc`, `--dev /dev`, and the sandbox
  bind-mounted at its real path. If `bwrap` is missing, the call returns
  `E_UNSAFE_TOOL_CONFIG`. On Windows a configured `sandbox_wrapper` (for example Windows Sandbox
  / Job Object based) is mandatory; without it the call returns `E_UNSAFE_TOOL_CONFIG`.
  Explicit `"require_os_sandbox": false` is an administrator opt-out and restores the old
  allowlist-only risk. `current_dir` alone is not a security boundary.

### RT13 closure (`require_os_sandbox: true` + `bwrap` / `sandbox_wrapper`)

RT13 is closed at the configuration level by default: the allowlist is combined with OS-level
isolation (`bwrap` on Unix or the configured `sandbox_wrapper`), and child processes receive
only the minimal base environment. Keep `require_os_sandbox: true` and install `bwrap` or
provide a Windows wrapper (AppContainer / Job Object / container). Do not allow arbitrary
`python -m unittest` over user scripts without OS isolation; opting out with
`"require_os_sandbox": false` is an explicit risk acceptance.

## `prism shell` / `prism_shell_step` (persistent session)

Each `prism-mcp` connection owns one `ShellSession`; `prism [--sandbox <dir>] shell` exposes
the same state machine as a line-oriented JSON REPL (one `(step (...))` per stdin line).

- The sandbox root is re-verified before every step (canonical path, reparse points,
  `FileId`); a junction/symlink swap between steps returns `E_SANDBOX`.
- Strict session taint is on by default: `read-file`, `exec` and `run-ir` set
  `tainted: true`; subsequent `write-file`, `append-file` and `exec` steps fail with
  `E_SESSION_TAINT` until the host-side `(step (reset-taint))` (`--no-strict-taint` is an
  explicit CLI opt-out). **Host vs. Model trust boundary:** `prism-mcp` denies
  model-initiated `(step (reset-taint))` with `E_TAINT_RESET_DENIED` and keeps
  `tainted: true`; only the host can opt in explicitly with
  `prism-mcp --allow-model-reset-taint`. Human CLI `prism shell` allows reset-taint by
  default. `tainted` and `fuel_left` are always reported in the step JSON.
- Fuel defaults to `500_000` (`read-file`/`write-file`/`append-file` 100, `exec` 1,000,
  `run-ir` 2,000); exhaustion returns `E_FUEL_EXHAUSTED`; reads above 1 MiB return
  `E_READ_LIMIT` and non-zero `exec` exits return `E_TOOL_EXIT`. Writes are capped at
  1 MiB/file and 5 MiB per session (`E_WRITE_QUOTA`), are atomic temp+rename, reject
  hardlinks on every platform via file-identity link count (`E_SANDBOX`), canonicalize
  existing paths before the protected-path check (blocking Windows 8.3 aliases), and are
  snapshotted for transactional `(step (undo-session))` rollback with preflight + mid-apply
  rollback (`E_UNDO`). Invalid UTF-8 step lines return `E_STEP_SYNTAX` JSON and the session
  continues; the GBNF string rule excludes raw control characters (`\x00-\x1f`).
- Paths must be sandbox-relative (no `..`, absolute paths, backslashes, `:` or reparse
  components); protected files (`Cargo.toml`, `package.json`, `.env*`, `.pem`, `.ssh`, `.git`,
  `prism-tools.json`, `.prism_backup/`, `.prism_mcp/`) return `E_PROTECTED_PATH`.
- `(step (exec "<tool>" "<arg>" ...))` reuses the `prism_exec_tool` allowlist, OS-sandbox
  and `env_clear()` policy, so it is disabled unless `--tools-config` was supplied.
- `(step (run-ir "<code>"))` runs the normal `check -> explain -> compile -> tests` Python
  pipeline inside the session; `(step (status))` reports session state.
- `prism shell --emit-gbnf` (and `docs/prism_shell.gbnf`) provides the host GBNF grammar
- restricting LLM output to valid `(step (...))` forms; `prism shell --emit-gbnf
- `--no-reset-taint` (and `docs/prism_shell_untrusted.gbnf`) exports the untrusted model
- grammar without the `reset-taint` rule so a constrained model cannot emit a taint reset.

## Sandbox Security (Poka-Yoke)

- At startup, `prism-mcp` checks `--sandbox <dir>` (default `cwd`): startup
  is blocked (exit 2, `E_SANDBOX`) for drive roots, system folders, directories containing
  `.env`/`.ssh`/`.pem` (`*.pem`), raw UNC/device paths (`\\...`, `//...`, `\\.\...`,
  `\\?\UNC\...`), and symlink/junction reparse points.
- After startup, the canonical path and Windows file identity (`FileId`) are stored;
  before every call to `prism_run`, `prism_inspect_map`, `prism_exec_tool` and
  `prism_shell_step`, the sandbox is re-verified (canonical path, reparse points, identity,
  `.prism_backup`) — if the directory/junction has been swapped, the tool does not run and
  returns `E_SANDBOX`.
- Every `prism_run` call executes in a temporary subdirectory
  `.prism_mcp/run-<pid>-<n>` inside `--sandbox`, then it is deleted.
- The `prism` CLI accepts a global `--sandbox <dir>`; output of protected files
  is blocked (`E_PROTECTED_PATH`) unless `--force` is passed.
- `prism undo` restores the latest auto-snapshot `.prism_backup/run-*`
  (the last 10 runs are kept).

## OpenCode Configuration

Example `opencode.json` / `opencode.jsonc`:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "prism-ir": {
      "type": "local",
      "command": [
        "C:\\path\\to\\Prism-IR\\prism-mcp.exe",
        "--sandbox",
        "C:\\path\\to\\safe-sandbox",
        "--lib-dir",
        "C:\\path\\to\\Prism-IR\\stdlib",
        "--tools-config",
        "C:\\path\\to\\Prism-IR\\prism-tools.json"
      ],
      "enabled": true
    }
  }
}
```

`--allow-model-reset-taint` is an explicit host opt-in; without it `prism_shell_step`
denies model-initiated `reset-taint` with `E_TAINT_RESET_DENIED`. `--tools-config` may be omitted — then `prism_exec_tool` is completely disabled.
`--sandbox` must be a separate working folder (not a root/system folder, not a
UNC/device path and not a symlink/junction, with no `.env`/`.ssh`/`*.pem`). Remember:
`--sandbox` and `current_dir` remain path-resolution guards; with the default
`require_os_sandbox: true`, `prism_exec_tool` additionally runs allowed tools through `bwrap`
(Unix) or the configured `sandbox_wrapper` (Windows). On Windows, add `sandbox_wrapper` to
`prism-tools.json` or the tool call returns `E_UNSAFE_TOOL_CONFIG`. `--lib-dir` is optional: the
server will find `stdlib` next to the binary/repository. For Python, you can set
`PRISM_PYTHON`.

### Example of a safe `prism-tools.json` for Terminal-Bench

The file must be located **outside** the sandbox (for example, next to `prism-mcp.exe` or in the project
root) and must not be overwritten from the sandbox.

```json
{
  "timeout_ms": 15000,
  "max_output_bytes": 65536,
  "require_os_sandbox": true,
  "tools": {
    "cargo": {
      "binary": "cargo",
      "subcommands": ["check", "test"],
      "flags": ["--quiet", "--locked", "--offline", "--all-targets", "--workspace", "--no-run"],
      "allow_positional": false,
      "max_args": 8
    },
    "git": {
      "binary": "git",
      "subcommands": ["status", "diff"],
      "flags": ["--short", "--porcelain", "--stat", "--name-only", "--no-color"],
      "allow_positional": true,
      "max_args": 8
    },
    "python": {
      "binary": "python",
      "subcommands": ["-m unittest", "-m unittest discover"],
      "flags": ["-v", "-q"],
      "allow_positional": true,
      "max_args": 8
    }
  }
}
```

`subcommands` can be an array of strings (a string with a space is treated as a
sequence of argv tokens, for example `"-m unittest"`) or an array of arrays of
tokens. `tools` can also be an array of objects with a `"name"` field.
With `"require_os_sandbox": true` (the default), Linux auto-selects `bwrap` when it is on PATH;
Windows requires an explicit `"sandbox_wrapper"` array in the config unless the administrator
sets `"require_os_sandbox": false` with documented risk. On Windows, if `python` is not on PATH,
specify a safe wrapper/alias or use `py` with the subcommand `"-3.12 -m unittest"`.

## Example JSON-RPC Session

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"prism_run","arguments":{"code":"(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"prism_inspect_map","arguments":{"code":"...","format":"mermaid"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"prism_exec_tool","arguments":{"tool":"git","args":["status","--short"]}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"prism_shell_step","arguments":{"step":"(step (write-file \"notes/a.txt\" \"hi\"))"}}}
```

Responses are one line of JSON (`\n`-delimited), stdout contains only JSON-RPC; argument
validation errors are returned as JSON-RPC `-32602`, an unknown method — `-32601`,
compilation/run errors/`exec_guard` denials — as a tool result with `isError: true` and
`structuredContent`.
