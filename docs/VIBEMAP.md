# VibeMap Native MVP (`prism map`)

Zero-dependency visualization of a compiled Prism-IR program (main module + LEL libraries).
The command validates the program with the same pipeline as `prism check` and then emits a
deterministic map of modules, functions, capabilities, I/O usage, bounded loops and
call-graph edges.

## CLI

```text
prism map <file.prism> [--lib-dir <dir>] [--format html|json|mermaid] [--out <path>]
```

- `--format html` (default): self-contained interactive HTML file (inline CSS + vanilla JS +
  SVG, no CDN/network/fonts), with filter/search, click-to-inspect, pan/zoom, capability
  colors and call edges.
- `--format json`: deterministic machine schema `prism.map/1`.
- `--format mermaid`: deterministic `flowchart LR` with module subgraphs, capability classes,
  loop/I/O badges and call edges.
- `--out <path>` writes the report to a file (stdout stays empty); without it output goes to
  stdout.
- Exit codes follow the compiler contract: `0` ok, `1` input/compile error (JSON diagnostics),
  `2` CLI usage or output-write error.

## JSON schema (`prism.map/1`)

Top-level fields: `schema`, `generator` (`"VibeMap Native MVP"`), `compiler_version`,
`hardening`, `source_sha256`, `summary`, `modules`, `nodes`, `edges`.

- `summary`: `modules`, `functions`, `tests`, `edges`, `call_sites`, `loop_functions`,
  `io_functions`, `by_capability` (`none`, `fs_read`, `fs_write`).
- `modules[]`: `name` (`main` for the entry module), `kind` (`main`/`library`), `file`,
  `sha256`, `exports[]`, `functions`.
- `nodes[]`: `id` (`<module>::<function>`), `module`, `name`, `cap`, `params` (`name:type`),
  `ret`, `line`, `col`, `pre`, `post`, `examples`, `exported`, `has_loop`, `io_forms[]`,
  `calls[]` (outgoing node ids), `callers[]` (incoming node ids).
- `edges[]`: deduplicated `from`, `to`, `line`, `col` (first call site) and `count`
  (number of call sites).

Node ids, arrays and JSON keys are emitted in deterministic order; the report contains no
timestamps or random values. The JSON data embedded in the HTML report is escaped safely
(`<`, `>`, `&`, U+2028/U+2029 escaped) and all text is rendered with `textContent`.

