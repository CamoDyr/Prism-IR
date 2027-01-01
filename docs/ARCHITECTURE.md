# Prism-IR Architecture (v1.0.0)

Prism-IR is a dependency-free Rust workspace (single crate, two binaries) that compiles a
typed S-expression IR to safe Rust (`std` or `no_std` S&W:GB) and pure Python 3.

## Pipeline

1. **Front end** — `lexer*.rs`, `v10_lex*.rs`, `parser*.rs`, `v10_p_*.rs`, `literals.rs`
   build the AST (`ast*.rs`, `v10_ast.rs`). Comment handling in the parser is separate from
   the comment-free GBNF grammars (`gbnf.rs`, `v10_gbnf.rs`) used for constrained decoding.
2. **Semantic checks** — `types*.rs`, `type_*.rs`, `calls.rs`, `loop_check.rs`, `taint.rs`
   (legacy v09) and `v10_check*.rs`, `v10_expr*.rs`, `v10_ops*.rs`, `v10_taint.rs`,
   `v10_loopcheck.rs`, `v10_stack*.rs` (v10/sw-gb). Contracts, example literals, capability
   lattice, taint isolation, fuel/depth bounds and stack budgets are checked before codegen.
3. **Code generation** — `codegen_*.rs` (v09 Rust/Python), `v10_cg_*.rs` (v10/sw-gb),
   `codegen_fs_*.rs`/`v10_cg_runtime_std.rs`/`v10_cg_pyrt.rs` (shared hardened runtime
   fragments: canonical sandbox paths, junction/hardlink checks, 1 MiB/5 MiB quotas,
   atomic writes). v10 Rust `str` uses `Cow<'static, str>` (no `Box::leak`).
4. **Explain / manifest / rules** — `explain*.rs`, `manifest.rs`, `v10_rules.rs` emit
   deterministic `prism.explain/1` JSON/Markdown and `manifest` schema 1.1 with real hashes,
   library origins and R01..R28 rule statuses.
5. **MCP and prism shell** — `mcp_server.rs`, `mcp_rpc.rs`, `mcp_policy*.rs`,
   `mcp_tools.rs`, `mcp_run_exec.rs`, `shell_*.rs`, `sandbox_guard.rs`, `fs_identity.rs`,
   `process_guard*.rs` implement stdio JSON-RPC tools (`prism_run`, `prism_inspect_map`,
   `prism_exec_tool`, `prism_shell_step`, `prism_undo`) with one connection-scoped
   taint/fuel lock, strict taint on read/run/exec, and process-tree containment.
6. **Backups / undo** — `backup_*.rs` provides transactional snapshots and registry-verified
   undo; `backup_path.rs`/`backup_alias.rs` enforce protected-path and output-alias policy.
7. **CLI** — `main.rs`, `cli_support.rs`, `v10_cli.rs`, `main_catalog.rs`, `explain_cli.rs`,
   `vibemap_cli.rs`, `shell_cli.rs` dispatch the commands and render JSON diagnostics.

## Invariants

- Zero external crates (`Cargo.toml` `[dependencies]` empty); every `src/*.rs` ≤ 300 lines.
- Generated Rust starts with `#![forbid(unsafe_code)]` (and `#![no_std]` for sw-gb); the
  compiler's only `unsafe` is documented OS FFI in `fs_identity.rs` and `process_guard_*.rs`.
- Diagnostics are deterministic JSON sorted by `(line, col, code)` and capped in the v10
  checker (`E_DIAG_LIMIT`) to bound hostile-input output growth.
- MCP tools share one `ShellSession`: validation/identity denials are free; taint is one-way
  until host reset; writes/exec/run-ir/undo are gated consistently.
- Python and Rust v10 targets share depth 64, fuel accounting and strict example validation.

## Extension points

- Add a builtin/expression form in `v10_p_*.rs`, `v10_ast.rs`, `v10_check.rs`/`v10_expr*.rs`,
  `v10_cg_rust.rs`/`v10_cg_py*.rs`, `v10_rules.rs`, and `docs/SPEC_v1.0.md`.
- Keep new helpers in new files when a file approaches 300 lines; `scripts/verify.ps1`
  enforces the limit and the full test/CLI contract.
