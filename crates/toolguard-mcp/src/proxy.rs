use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tracing::{debug, error, info, warn};

use toolguard_core::{GuardVerdict, ToolDefinition, ToolGuard};

use crate::jsonrpc::{JsonRpcId, JsonRpcMessage, JsonRpcResponse};

/// Action to take on an incoming client message.
#[derive(Debug, PartialEq)]
pub enum ClientAction {
    /// Message should be forwarded to the upstream MCP server.
    ForwardToUpstream(String),
    /// Message was intercepted and handled directly; response should be returned to client.
    ReplyToClientDirectly(String),
}

/// Action to take on an incoming upstream server message.
#[derive(Debug, PartialEq)]
pub enum UpstreamAction {
    /// Message should be forwarded to the client.
    ForwardToClient(String),
}

/// Core protocol engine that processes and filters MCP JSON-RPC messages.
pub struct McpProxy {
    guard: Arc<ToolGuard>,
    pending_tool_list_requests: Mutex<HashSet<JsonRpcId>>,
}

impl McpProxy {
    pub fn new(guard: Arc<ToolGuard>) -> Self {
        Self {
            guard,
            pending_tool_list_requests: Mutex::new(HashSet::new()),
        }
    }

    pub fn guard(&self) -> &ToolGuard {
        &self.guard
    }

    /// Evaluates an incoming line from the client (e.g. Claude Desktop or agent).
    pub fn handle_client_line(&self, line: &str) -> ClientAction {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return ClientAction::ForwardToUpstream(line.to_string());
        }

        let parsed: Result<JsonRpcMessage, _> = serde_json::from_str(trimmed);
        let Ok(JsonRpcMessage::Request(mut req)) = parsed else {
            // Notifications or unparseable frames pass through untouched
            return ClientAction::ForwardToUpstream(line.to_string());
        };

        if req.method == "tools/list" {
            // Track request ID so we can intercept the response
            let mut pending = self.pending_tool_list_requests.lock().unwrap();
            pending.insert(req.id.clone());
            debug!(request_id = ?req.id, "Tracking tools/list request");
            return ClientAction::ForwardToUpstream(line.to_string());
        }

        if req.method == "tools/call" {
            if let Some(ref mut params) = req.params {
                let tool_name = params
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();

                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));

                debug!(tool = %tool_name, "Intercepting tools/call");

                let verdict = self.guard.guard_call(&tool_name, arguments, None);
                match verdict {
                    GuardVerdict::Pass {
                        arguments: coerced,
                        flags,
                        latency_us,
                    } => {
                        debug!(
                            tool = %tool_name,
                            coercions = flags.len(),
                            latency_us = latency_us,
                            "Tool call passed guard; forwarding"
                        );
                        // Update arguments with coerced values
                        if let Some(params_obj) = params.as_object_mut() {
                            params_obj.insert("arguments".to_string(), coerced);
                        }
                        let rewritten_json = serde_json::to_string(&req)
                            .unwrap_or_else(|_| line.to_string());
                        return ClientAction::ForwardToUpstream(rewritten_json);
                    }
                    GuardVerdict::Reject {
                        error_message,
                        latency_us,
                        ..
                    } => {
                        info!(
                            tool = %tool_name,
                            latency_us = latency_us,
                            "Tool call rejected by guard; short-circuiting upstream"
                        );
                        let err_resp = JsonRpcResponse::tool_error(req.id, &error_message);
                        let serialized = serde_json::to_string(&err_resp).unwrap();
                        return ClientAction::ReplyToClientDirectly(serialized);
                    }
                }
            }
        }

        ClientAction::ForwardToUpstream(line.to_string())
    }

    /// Evaluates an incoming line from the upstream MCP server.
    pub fn handle_upstream_line(&self, line: &str) -> UpstreamAction {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return UpstreamAction::ForwardToClient(line.to_string());
        }

        let parsed: Result<JsonRpcMessage, _> = serde_json::from_str(trimmed);
        if let Ok(JsonRpcMessage::Response(ref resp)) = parsed {
            let was_pending = {
                let mut pending = self.pending_tool_list_requests.lock().unwrap();
                pending.remove(&resp.id)
            };

            if was_pending {
                // Intercept tools/list response to register schemas
                if let Some(tools_arr) = resp
                    .result
                    .as_ref()
                    .and_then(|r| r.get("tools"))
                    .and_then(|t| t.as_array())
                {
                    self.register_tools_from_list(tools_arr);
                }
            }
        } else if let Ok(JsonRpcMessage::Notification(ref notif)) = parsed {
            if notif.method == "notifications/tools/list_changed" {
                info!("Upstream server notified tools/list_changed; clearing cached tool schemas");
                self.guard.registry().clear();
            }
        }

        UpstreamAction::ForwardToClient(line.to_string())
    }

    fn register_tools_from_list(&self, tools_arr: &[Value]) {
        for tool in tools_arr {
            let Some(name) = tool.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let description = tool.get("description").and_then(|d| d.as_str());
            let input_schema = tool
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({"type": "object"}));

            let mut def = ToolDefinition::new(name, input_schema);
            if let Some(desc) = description {
                def = def.with_description(desc);
            }

            match self.guard.register_tool(def) {
                Ok(()) => info!(tool = %name, "Registered tool from MCP tools/list"),
                Err(e) => warn!(tool = %name, error = %e, "Failed to compile tool schema"),
            }
        }
    }

    /// Launches an upstream MCP child process and transparently proxies stdio.
    pub async fn run_stdio_proxy(&self, command: &str, args: &[String]) -> Result<(), String> {
        info!(command = %command, args = ?args, "Starting upstream MCP server process");

        let mut child = Command::new(command)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .map_err(|e| format!("Failed to spawn upstream MCP command '{command}': {e}"))?;

        let child_stdin = child.stdin.take().ok_or("Failed to open child stdin")?;
        let child_stdout = child.stdout.take().ok_or("Failed to open child stdout")?;

        let mut child_writer = child_stdin;
        let mut child_reader = BufReader::new(child_stdout).lines();

        let mut client_reader = BufReader::new(tokio::io::stdin()).lines();
        let mut client_writer = tokio::io::stdout();

        loop {
            tokio::select! {
                // Incoming line from client (e.g. Claude Desktop)
                client_res = client_reader.next_line() => {
                    match client_res {
                        Ok(Some(line)) => {
                            match self.handle_client_line(&line) {
                                ClientAction::ForwardToUpstream(forward_line) => {
                                    if let Err(e) = child_writer.write_all(forward_line.as_bytes()).await {
                                        error!("Failed writing to upstream server stdin: {e}");
                                        break;
                                    }
                                    if let Err(e) = child_writer.write_all(b"\n").await {
                                        error!("Failed writing newline to upstream server stdin: {e}");
                                        break;
                                    }
                                    let _ = child_writer.flush().await;
                                }
                                ClientAction::ReplyToClientDirectly(reply_line) => {
                                    if let Err(e) = client_writer.write_all(reply_line.as_bytes()).await {
                                        error!("Failed writing direct reply to client stdout: {e}");
                                        break;
                                    }
                                    if let Err(e) = client_writer.write_all(b"\n").await {
                                        error!("Failed writing newline to client stdout: {e}");
                                        break;
                                    }
                                    let _ = client_writer.flush().await;
                                }
                            }
                        }
                        Ok(None) => {
                            debug!("Client stdin reached EOF; shutting down proxy");
                            break;
                        }
                        Err(e) => {
                            error!("Error reading client stdin: {e}");
                            break;
                        }
                    }
                }

                // Incoming line from upstream MCP server
                upstream_res = child_reader.next_line() => {
                    match upstream_res {
                        Ok(Some(line)) => {
                            let UpstreamAction::ForwardToClient(forward_line) = self.handle_upstream_line(&line);
                            if let Err(e) = client_writer.write_all(forward_line.as_bytes()).await {
                                error!("Failed writing upstream message to client stdout: {e}");
                                break;
                            }
                            if let Err(e) = client_writer.write_all(b"\n").await {
                                error!("Failed writing newline to client stdout: {e}");
                                break;
                            }
                            let _ = client_writer.flush().await;
                        }
                        Ok(None) => {
                            debug!("Upstream server stdout reached EOF");
                            break;
                        }
                        Err(e) => {
                            error!("Error reading upstream server stdout: {e}");
                            break;
                        }
                    }
                }
            }
        }

        let _ = child.kill().await;
        Ok(())
    }
}
