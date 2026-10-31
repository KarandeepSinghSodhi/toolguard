//! # ToolGuard MCP
//!
//! Model Context Protocol (MCP) transparent stdio proxy and middleware.
//! Intercepts `tools/list` to compile tool schemas dynamically, and intercepts `tools/call`
//! to validate and coerce arguments before forwarding to the upstream MCP server.

pub mod jsonrpc;
pub mod proxy;

pub use jsonrpc::{JsonRpcId, JsonRpcMessage, JsonRpcRequest, JsonRpcResponse};
pub use proxy::{ClientAction, McpProxy, UpstreamAction};
