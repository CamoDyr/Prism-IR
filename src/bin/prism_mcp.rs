//! `prism-mcp` binary entry point (std-only JSON-RPC MCP server for OpenCode).

fn main() {
    prism::mcp_server::run_cli();
}
