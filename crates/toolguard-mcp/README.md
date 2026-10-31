# toolguard-mcp

[![Crates.io](https://img.shields.io/crates/v/toolguard-mcp.svg)](https://crates.io/crates/toolguard-mcp)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/KarandeepSinghSodhi/toolguard)

Transparent Model Context Protocol (MCP) stdio and HTTP middleware for real-time LLM tool call validation, safe coercion, and self-correction error rendering.

Part of the [ToolGuard](https://github.com/KarandeepSinghSodhi/toolguard) workspace.

## Features

- **Transparent Stdio Middleware**: Spawns and proxies any underlying MCP server (e.g. Postgres, SQLite, Filesystem, GitHub) with zero configuration.
- **Dynamic Schema Invalidation**: Automatically intercepts and caches schemas from `tools/list` responses and handles `notifications/tools/list_changed`.
- **In-flight Interception & Auto-Repair**: Rewrites malformed `tools/call` JSON-RPC arguments before forwarding them to the backend server.
- **Protocol-Compliant Error Short-Circuiting**: Returns schema violations as MCP tool results with `isError: true`, allowing the model to recover in the next conversational turn without breaking the agent loop.

## Architecture

```
Agent / Client  <--- stdio --->  [ toolguard-mcp ]  <--- stdio --->  Target Server
                                        |
                             Schema Validation & Coercion
                               (toolguard-core engine)
```

## Usage as a Library

```toml
[dependencies]
toolguard-mcp = "0.1.0"
toolguard-core = "0.1.0"
tokio = { version = "1.0", features = ["full"] }
```

```rust
use toolguard_mcp::McpProxy;
use toolguard_core::{Guard, CoercionMode};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let guard = Guard::new(CoercionMode::Lenient);
    let mut proxy = McpProxy::new(guard, "npx", &["-y", "@modelcontextprotocol/server-postgres", "postgres://localhost/db"]);
    
    proxy.run().await?;
    Ok(())
}
```

## License

Licensed under either [MIT](https://opensource.org/licenses/MIT) or [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0).
