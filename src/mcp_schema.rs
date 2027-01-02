//! MCP tools/list schemas for the std-only Prism MCP server.

use crate::mcp_json::{arr, b, obj, s, Json};

fn schema_obj(props: Vec<(&str, Json)>, required: Vec<&str>) -> Json {
    obj(vec![
        ("type", s("object")),
        ("properties", obj(props)),
        ("required", arr(required.into_iter().map(s).collect())),
        ("additionalProperties", b(false)),
    ])
}

fn run_tool() -> Json {
    obj(vec![
        ("name", s("prism_run")),
        ("description", s("Run Prism-IR check -> explain -> compile -> sandboxed tests on inline `code` or a sandbox-relative `.prism` `file` assembled with prism_shell_step. Default target is fast python; errors return compact diagnostics with COMPACT_RULES.")),
        (
            "inputSchema",
            schema_obj(
                vec![
                    ("code", obj(vec![("type", s("string")), ("description", s("Inline Prism-IR S-expression module source. Provide either code or file."))])),
                    ("file", obj(vec![("type", s("string")), ("description", s("Sandbox-relative path to a .prism module file, e.g. module.prism. Provide either code or file."))])),
                    ("target", obj(vec![("type", s("string")), ("enum", arr(vec![s("python"), s("rust"), s("rust-nostd")])), ("default", s("python"))])),
                    ("lib_dir", obj(vec![("type", s("string")), ("default", s("stdlib"))])),
                    ("profile", obj(vec![("type", s("string")), ("enum", arr(vec![s("v09"), s("v10"), s("sw-gb")])), ("default", s("v09")), ("description", s("Profile: v09 default, v10, or sw-gb."))])),
                ],
                vec![],
            ),
        ),
    ])
}

fn map_tool() -> Json {
    obj(vec![
        ("name", s("prism_inspect_map")),
        ("description", s("VibeMap (Zero-Trust Module X-Ray): inspect v09/v10/sw-gb functions, signatures, capabilities, contracts, taint flow, static stack budget (65536 B for sw-gb), call depth and call graph as compact mermaid, json or html. Use before editing multi-function modules and after E_STACK_BUDGET, E_TAINT_*, E_CALL_DEPTH or stdlib import/link diagnostics.")),
        (
            "inputSchema",
            schema_obj(
                vec![
                    ("code", obj(vec![("type", s("string")), ("description", s("Prism-IR S-expression module source."))])),
                    ("format", obj(vec![("type", s("string")), ("enum", arr(vec![s("mermaid"), s("json"), s("html")])), ("default", s("mermaid"))])),
                    ("profile", obj(vec![("type", s("string")), ("enum", arr(vec![s("v09"), s("v10"), s("sw-gb")])), ("default", s("v09")), ("description", s("Profile: v09 (legacy), v10 or sw-gb. VibeMap reports profile-specific taint/stack/call graph."))])),
                ],
                vec!["code"],
            ),
        ),
    ])
}

fn undo_tool() -> Json {
    obj(vec![
        ("name", s("prism_undo")),
        ("description", s("Restore the latest `.prism_backup/run-*` output snapshot inside the verified sandbox using the same transactional guards as `prism undo`.")),
        (
            "inputSchema",
            schema_obj(vec![], vec![]),
        ),
    ])
}

fn exec_tool() -> Json {
    obj(vec![
        ("name", s("prism_exec_tool")),
        ("description", s("Run an explicitly whitelisted external CLI tool (e.g. cargo/git/python) inside the verified sandbox. Safe-by-Default: disabled unless prism-mcp was started with --tools-config prism-tools.json outside the sandbox. Rejects shell metacharacters, '..', absolute paths and stop-listed binaries.")),
        (
            "inputSchema",
            schema_obj(
                vec![
                    ("tool", obj(vec![("type", s("string")), ("description", s("Tool name from prism-tools.json."))])),
                    (
                        "args",
                        obj(vec![
                            ("type", s("array")),
                            ("items", obj(vec![("type", s("string"))])),
                            ("default", arr(vec![])),
                            ("description", s("Argument vector passed directly to Command::new without a shell.")),
                        ]),
                    ),
                ],
                vec!["tool"],
            ),
        ),
    ])
}

fn shell_tool() -> Json {
    obj(vec![
        ("name", s("prism_shell_step")),
        ("description", s("Execute one persistent `prism shell` step, e.g. (step (write-file \"notes/a.txt\" \"hi\")), (step (read-file \"notes/a.txt\")), (step (reset-taint)), (step (undo-session)). Returns deterministic JSON with status, code, tainted, fuel_left and output. Read/exec/run-ir steps taint the session until reset-taint.")),
        (
            "inputSchema",
            schema_obj(
                vec![
                    (
                        "step",
                        obj(vec![
                            ("type", s("string")),
                            ("description", s("One (step (...)) S-expression command matching prism shell --emit-gbnf.")),
                        ]),
                    ),
                    (
                        "profile",
                        obj(vec![
                            ("type", s("string")),
                            ("enum", arr(vec![s("v09"), s("v10"), s("sw-gb")])),
                            ("default", s("v09")),
                            ("description", s("Profile for run-ir steps: v09 default, v10, or sw-gb.")),
                        ]),
                    ),
                ],
                vec!["step"],
            ),
        ),
    ])
}

pub fn tools_schema() -> Json {
    arr(vec![
        run_tool(),
        map_tool(),
        exec_tool(),
        shell_tool(),
        undo_tool(),
    ])
}
