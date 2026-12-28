# Prism MCP for OpenCode (`prism-mcp`, v0.8)

`prism-mcp.exe` — a standalone MCP server on pure Rust `std` (JSON-RPC 2.0,
newline-delimited, stdio). There are no external dependencies in Cargo.toml; the server invokes
the built-in `prism` compiler, local `python` / `rustc` for tests, and — only with
explicit permission — external utilities from the declarative allowlist.

## Capabilities

- `prism_run(code, target="python"|"rust", lib_dir="stdlib")` — pipeline
  `check → explain → compile → sandboxed run`:
  - uses the fast `--target python` by default;
  - `target="rust"` compiles via `rustc --edition 2021 --test -D warnings`;
  - on error returns a compact diagnostic (`compact`) with `repair_rules` =
    `COMPACT_RULES` (exact `expected_report` path, matching examples to the status,
    correct import aliases / no `to-f64` in i64 helpers);
  - a successful response contains `explain`: 22 rules, capabilities, static/runtime
    contracts, source SHA-256, and the run result.
- `prism_inspect_map(code, format="mermaid"|"json"|"html")` — dependency map:
  call nodes/edges, `cap`, pre/post contracts, `fuel` (default `100000`,
  `max_call_depth = 64`) and capability counts. `format=json` returns `prism.map/1`,
  `mermaid` — `flowchart LR`, `html` — self-contained HTML.
- `prism_exec_tool(tool, args)` — runs **only explicitly permitted** external utilities
  from `prism-tools.json` (for example, `cargo check`, `cargo test`, `git status`, `git diff`,
  `python -m unittest`). Returns structured JSON:
  `exit_code`, `stdout`, `stderr`, `duration_ms`, `truncated`, `status`, `tool`.
  On denial — `isError: true`, a code (`E_TOOL_DENIED`, `E_UNSAFE_TOOL_CONFIG`,
  `E_PROTECTED_PATH`, `E_TOOL_TIMEOUT`) and a compact `hint`.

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
- **Clean environment:** `env_clear()` + only `PATH`, `CARGO_HOME`, `RUSTUP_HOME`;
  tokens/secrets/keys from the parent environment are not passed through.
- **Sandbox and limits:** `current_dir` is fixed to the verified `--sandbox`
  directory; the default timeout is `15000 ms` (`timeout_ms`, hard limit 60000 ms);
  `stdout` and `stderr` are limited to `64 KB` each (`max_output_bytes`, maximum 65536);
  when exceeded, `truncated: true` is set; on timeout — `E_TOOL_TIMEOUT`.
- **Important: the allowlist is not OS isolation.** A permitted tool (for example,
  `python -m unittest`, `cargo`, `git`) executes code/commands inside the sandbox without
  OS isolation and can read and write outside the sandbox directory within the user's
  permissions. `current_dir` is not a security boundary. For real isolation,
  use a restricted token/account, a container, or ACLs; see the
  "Honest limits" section in `SECURITY.md`.

### Known allowlist boundary (`RT13`: launching OS-level interpreters/test runners without AppContainer)

`RT13` is an accepted and documented limitation: the `prism_exec_tool` allowlist is not an OS sandbox, and `py -3.12 -m unittest` executes a user test script with the permissions of the user's process and can read/write outside the sandbox directory (for example, `../outside/...`). `current_dir` is not a security boundary.

**For a strict zero-trust environment:** in `prism-tools.json`, do not allow an arbitrary `python -m unittest` over user scripts inside the sandbox without OS isolation. Use `cargo test` on pre-vetted code, or run the process under a restricted OS token (AppContainer / Job Object / ACL / container).

## Sandbox Security (Poka-Yoke)

- At startup, `prism-mcp` checks `--sandbox <dir>` (default `cwd`): startup
  is blocked (exit 2, `E_SANDBOX`) for drive roots, system folders, directories containing
  `.env`/`.ssh`/`.pem` (`*.pem`), raw UNC/device paths (`\\...`, `//...`, `\\.\...`,
  `\\?\UNC\...`), and symlink/junction reparse points.
- After startup, the canonical path and Windows file identity (`FileId`) are stored;
  before every call to `prism_run`, `prism_inspect_map`, and `prism_exec_tool`,
  the sandbox is re-verified (canonical path, reparse points, identity, `.prism_backup`)
  — if the directory/junction has been swapped, the tool does not run and returns `E_SANDBOX`.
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

`--tools-config` may be omitted — then `prism_exec_tool` is completely disabled.
`--sandbox` must be a separate working folder (not a root/system folder, not a
UNC/device path and not a symlink/junction, with no `.env`/`.ssh`/`*.pem`). Remember:
`--sandbox` and `current_dir` are not an OS security boundary — a permitted
allowlist tool (for example, `python -m unittest`) can read/write outside the
directory; real isolation requires a restricted token/user, a container,
or ACLs (see `SECURITY.md`). `--lib-dir` is optional: the server will find `stdlib` next to the
binary/repository. For Python, you can set `PRISM_PYTHON`.

### Example of a safe `prism-tools.json` for Terminal-Bench

The file must be located **outside** the sandbox (for example, next to `prism-mcp.exe` or in the project
root) and must not be overwritten from the sandbox.

```json
{
  "timeout_ms": 15000,
  "max_output_bytes": 65536,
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
On Windows, if `python` is not on PATH, specify a safe wrapper/alias or
use `py` with the subcommand `"-3.12 -m unittest"`.

## Example JSON-RPC Session

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"prism_run","arguments":{"code":"(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"prism_inspect_map","arguments":{"code":"...","format":"mermaid"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"prism_exec_tool","arguments":{"tool":"git","args":["status","--short"]}}}
```

Responses are one line of JSON (`\n`-delimited), stdout contains only JSON-RPC; argument
validation errors are returned as JSON-RPC `-32602`, an unknown method — `-32601`,
compilation/run errors/`exec_guard` denials — as a tool result with `isError: true` and
`structuredContent`.
