use serde_json::json;
use std::sync::Arc;
use toolguard_core::ToolGuard;
use toolguard_mcp::{ClientAction, McpProxy};

#[test]
fn test_mcp_proxy_schema_learning_and_interception() {
    let guard = Arc::new(ToolGuard::default());
    let proxy = McpProxy::new(guard.clone());

    // 1. Client sends tools/list request (id: 1)
    let client_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let action = proxy.handle_client_line(&client_req.to_string());
    assert!(matches!(action, ClientAction::ForwardToUpstream(_)));

    // 2. Upstream server responds to tools/list (id: 1)
    let upstream_resp = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "tools": [
                {
                    "name": "read_file",
                    "description": "Reads a file from disk",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string" },
                            "offset": { "type": "integer" }
                        },
                        "required": ["path"]
                    }
                }
            ]
        }
    });
    let _ = proxy.handle_upstream_line(&upstream_resp.to_string());

    // Verify guard now contains 'read_file'
    assert!(guard.registry().contains("read_file"));

    // 3. Client calls 'read_file' with stringified offset "100" (should coerce to 100)
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "read_file",
            "arguments": {
                "path": "Cargo.toml",
                "offset": "100"
            }
        }
    });

    let call_action = proxy.handle_client_line(&call_req.to_string());
    match call_action {
        ClientAction::ForwardToUpstream(forwarded) => {
            let parsed: serde_json::Value = serde_json::from_str(&forwarded).unwrap();
            let args = &parsed["params"]["arguments"];
            assert_eq!(args["path"], "Cargo.toml");
            assert_eq!(args["offset"], 100); // Successfully coerced to integer!
        }
        _ => panic!("Expected ForwardToUpstream with coerced arguments"),
    }

    // 4. Client calls 'read_file' missing required "path" (should short-circuit and reject)
    let bad_call = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "read_file",
            "arguments": {
                "offset": 50
            }
        }
    });

    let bad_action = proxy.handle_client_line(&bad_call.to_string());
    match bad_action {
        ClientAction::ReplyToClientDirectly(reply) => {
            let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(parsed["id"], 3);
            assert_eq!(parsed["result"]["isError"], true);
            let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("path"));
            assert!(text.contains("required field is missing"));
        }
        _ => panic!("Expected ReplyToClientDirectly with error"),
    }
}

#[test]
fn test_mcp_proxy_tools_list_changed_notification() {
    let guard = Arc::new(ToolGuard::default());
    let proxy = McpProxy::new(guard.clone());

    // Register a tool initially via upstream response
    let upstream_resp = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "tools": [
                {
                    "name": "initial_tool",
                    "inputSchema": { "type": "object" }
                }
            ]
        }
    });

    // Simulate tracking request id 1
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let _ = proxy.handle_client_line(&req.to_string());
    let _ = proxy.handle_upstream_line(&upstream_resp.to_string());
    assert!(guard.registry().contains("initial_tool"));

    // Now upstream sends notifications/tools/list_changed
    let notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/tools/list_changed",
        "params": {}
    });
    let _ = proxy.handle_upstream_line(&notif.to_string());

    // Cached registry should now be cleared
    assert!(!guard.registry().contains("initial_tool"));
}

#[test]
fn test_mcp_proxy_toolguard_validate_declaration_and_hints() {
    let guard = Arc::new(ToolGuard::default());
    let proxy = McpProxy::new(guard.clone());

    // Simulate upstream server responding to tools/list with toolguard_validate and OpenAI/MCP hints
    let upstream_resp = json!({
        "jsonrpc": "2.0",
        "id": "list-1",
        "result": {
            "tools": [
                {
                    "name": "toolguard_validate",
                    "title": "Validate and Coerce LLM Tool Arguments",
                    "description": "Validates arguments against a JSON schema in <50µs.",
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false,
                    "annotations": {
                        "readOnlyHint": true,
                        "destructiveHint": false,
                        "idempotentHint": true,
                        "openWorldHint": false
                    },
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tool_name": { "type": "string" },
                            "schema": { "type": "object" },
                            "arguments": { "type": "object" }
                        },
                        "required": ["tool_name", "schema", "arguments"]
                    }
                }
            ]
        }
    });

    // Client requests tools/list
    let client_req =
        json!({ "jsonrpc": "2.0", "id": "list-1", "method": "tools/list", "params": {} });
    let _ = proxy.handle_client_line(&client_req.to_string());
    let _ = proxy.handle_upstream_line(&upstream_resp.to_string());

    // Verify toolguard_validate is registered in the guard registry
    assert!(guard.registry().contains("toolguard_validate"));

    // Verify proxy can intercept calls to toolguard_validate
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": "call-1",
        "method": "tools/call",
        "params": {
            "name": "toolguard_validate",
            "arguments": {
                "tool_name": "weather_api",
                "schema": {
                    "type": "object",
                    "properties": {
                        "location": { "type": "string" }
                    }
                },
                "arguments": {
                    "location": "San Francisco"
                }
            }
        }
    });

    let action = proxy.handle_client_line(&call_req.to_string());
    assert!(matches!(action, ClientAction::ForwardToUpstream(_)));
}
