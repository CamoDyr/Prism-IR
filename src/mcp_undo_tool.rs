//! MCP `prism_undo` tool: sandbox-scoped rollback of the latest `.prism_backup` snapshot.

use crate::mcp_json::{b, n, obj, s};
use crate::mcp_tools::{check_keys, error_outcome, ToolContext, ToolOutcome};

pub fn tool_undo(ctx: &ToolContext, args: &crate::mcp_json::Json) -> Result<ToolOutcome, String> {
    if let Err(d) = ctx.verify_sandbox() {
        return Ok(error_outcome("sandbox", &[d]));
    }
    check_keys(args, &[])?;
    match crate::backup::undo_last_in(&ctx.sandbox_root) {
        Ok((run, restored, removed)) => {
            let structured = obj(vec![
                ("ok", b(true)),
                ("status", s("ok")),
                ("run", s(&run)),
                ("restored", n(restored as i64)),
                ("removed", n(removed as i64)),
            ]);
            Ok(ToolOutcome {
                is_error: false,
                text: crate::mcp_json::to_string(&structured),
                structured,
            })
        }
        Err(d) => Ok(error_outcome("undo", &[d])),
    }
}
