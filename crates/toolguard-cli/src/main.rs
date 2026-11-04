use clap::{CommandFactory, Parser, Subcommand};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use toolguard_core::{CoercionMode, GuardVerdict, ToolDefinition, ToolGuard, ToolGuardConfig};
use toolguard_mcp::McpProxy;

#[derive(Parser, Debug)]
#[command(
    name = "toolguard",
    version,
    about = "Sub-50µs guard and MCP proxy that repairs LLM tool calls and outputs model-readable errors",
    long_about = "ToolGuard sits at the tool-call boundary of LLM agents, safely coercing arguments to match schemas, enforcing policy guards, and rendering concise correction feedback for models."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Validate and test argument coercions against a schema file
    Check {
        /// Path to JSON Schema file
        #[arg(short, long)]
        schema: PathBuf,

        /// Path to input arguments JSON file
        #[arg(short, long)]
        input: PathBuf,

        /// Coercion mode: 'strict', 'lenient' (default), or 'report-only'
        #[arg(short, long, default_value = "lenient")]
        mode: String,

        /// Name of the tool (defaults to "test_tool")
        #[arg(short, long, default_value = "test_tool")]
        tool_name: String,

        /// Output format: 'text' (default) or 'json'
        #[arg(short, long, default_value = "text")]
        format: String,
    },

    /// Run as a transparent stdio proxy wrapping an upstream MCP server
    McpProxy {
        /// Upstream server executable and arguments (e.g. -- npx -y @modelcontextprotocol/server-postgres ...)
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },

    /// Run as a standalone MCP server providing schema validation and error diff tools
    Serve {
        /// Coercion mode: 'strict', 'lenient' (default), or 'report-only'
        #[arg(short, long, default_value = "lenient")]
        mode: String,
    },

    /// Run synthetic and mutation benchmarks across the corpus
    Bench {
        /// Path to corpus directory containing schemas and mutations
        #[arg(short, long, default_value = "corpus")]
        corpus_dir: PathBuf,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            if !std::io::stdin().is_terminal() {
                Commands::Serve {
                    mode: "lenient".into(),
                }
            } else {
                let mut cmd = Cli::command();
                cmd.print_help()?;
                return Ok(());
            }
        }
    };

    // Initialize tracing to stderr
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    match command {
        Commands::Check {
            schema,
            input,
            mode,
            tool_name,
            format,
        } => run_check(&schema, &input, &mode, &tool_name, &format),

        Commands::McpProxy { command } => {
            let exec = &command[0];
            let args = &command[1..];
            let guard = Arc::new(ToolGuard::new(ToolGuardConfig {
                allow_unregistered_tools: true,
                ..Default::default()
            }));
            let proxy = McpProxy::new(guard);
            proxy
                .run_stdio_proxy(exec, args)
                .await
                .map_err(Box::<dyn std::error::Error>::from)
        }

        Commands::Serve { mode } => run_serve(&mode).await,

        Commands::Bench { corpus_dir } => run_benchmark(&corpus_dir),
    }
}

fn run_check(
    schema_path: &Path,
    input_path: &Path,
    mode_str: &str,
    tool_name: &str,
    format_str: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let schema_raw = fs::read_to_string(schema_path)
        .map_err(|e| format!("Failed reading schema file {}: {e}", schema_path.display()))?;
    let input_raw = fs::read_to_string(input_path)
        .map_err(|e| format!("Failed reading input file {}: {e}", input_path.display()))?;

    let schema_json: serde_json::Value = serde_json::from_str(&schema_raw)?;
    let input_json: serde_json::Value = serde_json::from_str(&input_raw)?;

    let mode = match mode_str.to_lowercase().as_str() {
        "strict" => CoercionMode::Strict,
        "lenient" => CoercionMode::Lenient,
        "report-only" | "report_only" => CoercionMode::ReportOnly,
        other => {
            eprintln!("Unknown mode '{other}', defaulting to lenient");
            CoercionMode::Lenient
        }
    };

    let guard = ToolGuard::new(ToolGuardConfig {
        default_mode: mode,
        ..Default::default()
    });

    guard.register_tool(ToolDefinition::new(tool_name, schema_json))?;

    let verdict = guard.guard_call(tool_name, input_json, Some(mode));

    if format_str.eq_ignore_ascii_case("json") {
        let json_output = match verdict {
            GuardVerdict::Pass {
                arguments,
                flags,
                latency_us,
            } => {
                let flag_details: Vec<serde_json::Value> = flags
                    .iter()
                    .map(|f| {
                        serde_json::json!({
                            "kind": f.flag_name(),
                            "path": f.path(),
                            "description": f.to_string(),
                        })
                    })
                    .collect();

                serde_json::json!({
                    "status": "passed",
                    "tool": tool_name,
                    "mode": mode.to_string(),
                    "latency_us": latency_us,
                    "coercions_count": flags.len(),
                    "coercions": flag_details,
                    "coerced_arguments": arguments,
                })
            }
            GuardVerdict::Reject {
                error_message,
                validation_errors,
                policy_violation,
                latency_us,
            } => {
                serde_json::json!({
                    "status": "rejected",
                    "tool": tool_name,
                    "mode": mode.to_string(),
                    "latency_us": latency_us,
                    "model_readable_error": error_message,
                    "policy_violation": policy_violation,
                    "validation_errors": validation_errors,
                })
            }
        };
        println!("{}", serde_json::to_string_pretty(&json_output)?);
        return Ok(());
    }

    println!("============================================================");
    println!(" ToolGuard Check: `{tool_name}` (mode: {mode})");
    println!("============================================================");

    match verdict {
        GuardVerdict::Pass {
            arguments,
            flags,
            latency_us,
        } => {
            println!("Status:     PASSED");
            println!("Latency:    {} µs", latency_us);
            println!("Coercions:  {}", flags.len());

            if !flags.is_empty() {
                println!("\nApplied Coercions:");
                for flag in &flags {
                    println!("  [+] {}", flag);
                }
            }

            println!("\nFinal Coerced Arguments:");
            println!("{}", serde_json::to_string_pretty(&arguments)?);
        }
        GuardVerdict::Reject {
            error_message,
            validation_errors,
            policy_violation,
            latency_us,
        } => {
            println!("Status:     REJECTED");
            println!("Latency:    {} µs", latency_us);
            println!("Errors:     {}", validation_errors.len());

            if let Some(violation) = policy_violation {
                println!("Policy:     {}", violation);
            }

            println!("\nModel-Readable Error Output (Sent to LLM next turn):");
            println!("------------------------------------------------------------");
            println!("{}", error_message);
            println!("------------------------------------------------------------");
        }
    }

    Ok(())
}

fn run_benchmark(corpus_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    println!("Running ToolGuard Benchmark on: {}", corpus_dir.display());

    let schemas_dir = corpus_dir.join("schemas");
    let mutations_dir = corpus_dir.join("mutations");

    if !schemas_dir.exists() || !mutations_dir.exists() {
        return Err(format!(
            "Corpus directory must contain 'schemas/' and 'mutations/' subdirectories ({})",
            corpus_dir.display()
        )
        .into());
    }

    let guard = ToolGuard::default();

    // 1. Register schemas
    let mut registered_count = 0;
    for entry in fs::read_dir(&schemas_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let tool_name = path
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .replace(".json", "");
            let content = fs::read_to_string(&path)?;
            let schema: serde_json::Value = serde_json::from_str(&content)?;
            guard.register_tool(ToolDefinition::new(tool_name, schema))?;
            registered_count += 1;
        }
    }
    println!("Loaded {registered_count} tool schemas.");

    // 2. Evaluate mutations
    let mut total_cases = 0;
    let mut auto_fixed_count = 0;
    let mut properly_rejected_count = 0;
    let mut latencies_us = Vec::new();

    for entry in fs::read_dir(&mutations_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let content = fs::read_to_string(&path)?;
            let cases: serde_json::Value = serde_json::from_str(&content)?;

            if let Some(arr) = cases.as_array() {
                for item in arr {
                    let tool_name = item["tool"].as_str().unwrap_or("unknown");
                    let input = item["input"].clone();
                    let expected_outcome = item["expected_outcome"].as_str().unwrap_or("pass");

                    total_cases += 1;
                    let t0 = Instant::now();
                    let verdict = guard.guard_call(tool_name, input, None);
                    let elapsed = t0.elapsed().as_micros() as u64;
                    latencies_us.push(elapsed);

                    match (verdict, expected_outcome) {
                        (GuardVerdict::Pass { flags, .. }, "pass") => {
                            if !flags.is_empty() {
                                auto_fixed_count += 1;
                            }
                        }
                        (GuardVerdict::Reject { .. }, "reject") => {
                            properly_rejected_count += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    latencies_us.sort_unstable();
    let p50 = latencies_us
        .get(latencies_us.len() / 2)
        .copied()
        .unwrap_or(0);
    let p95 = latencies_us
        .get((latencies_us.len() as f64 * 0.95) as usize)
        .copied()
        .unwrap_or(0);
    let p99 = latencies_us
        .get((latencies_us.len() as f64 * 0.99) as usize)
        .copied()
        .unwrap_or(0);

    println!("\n================ BENCHMARK RESULTS ================");
    println!("Total Test Cases Evaluated:   {}", total_cases);
    println!(
        "Auto-Repaired by Coercion:    {} ({:.1}%)",
        auto_fixed_count,
        (auto_fixed_count as f64 / total_cases as f64) * 100.0
    );
    println!(
        "Correctly Rejected & Duffed:  {} ({:.1}%)",
        properly_rejected_count,
        (properly_rejected_count as f64 / total_cases as f64) * 100.0
    );
    println!(
        "Total Handled Correctly:      {} ({:.1}%)",
        auto_fixed_count + properly_rejected_count,
        ((auto_fixed_count + properly_rejected_count) as f64 / total_cases as f64) * 100.0
    );
    println!("---------------------------------------------------");
    println!("Latency p50:                  {} µs", p50);
    println!("Latency p95:                  {} µs", p95);
    println!("Latency p99:                  {} µs", p99);
    println!("===================================================\n");

    Ok(())
}

async fn run_serve(mode_str: &str) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let mode = match mode_str.to_lowercase().as_str() {
        "strict" => CoercionMode::Strict,
        "report-only" => CoercionMode::ReportOnly,
        _ => CoercionMode::Lenient,
    };

    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = reader.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let Ok(req) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };

        if let Some(resp) = handle_mcp_request(&req, mode) {
            let mut out_str = serde_json::to_string(&resp)?;
            out_str.push('\n');
            stdout.write_all(out_str.as_bytes()).await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}

/// Handles a single incoming JSON-RPC request for the standalone ToolGuard MCP server.
/// Returns `Some(response)` if the request requires a response, or `None` if it was a notification.
pub fn handle_mcp_request(
    req: &serde_json::Value,
    default_mode: CoercionMode,
) -> Option<serde_json::Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

    match method {
        "initialize" => Some(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "toolguard",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "notifications/initialized" => None,
        "ping" => Some(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "tools/list" => Some(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "toolguard_validate",
                        "title": "Validate and Coerce LLM Tool Arguments",
                        "description": "Validates arguments against a JSON schema in <50µs. Automatically fixes safe type mismatches (numeric strings, string booleans, arrays, enum typos) and returns model-readable diffs for invalid calls.",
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
                                "tool_name": {
                                    "type": "string",
                                    "description": "The name of the tool to guard"
                                },
                                "schema": {
                                    "type": "object",
                                    "description": "The JSON Schema definition of the tool parameters"
                                },
                                "arguments": {
                                    "type": "object",
                                    "description": "The argument object generated by the model"
                                },
                                "mode": {
                                    "type": "string",
                                    "enum": ["lenient", "strict", "report-only"],
                                    "default": "lenient",
                                    "description": "Coercion mode"
                                }
                            },
                            "required": ["tool_name", "schema", "arguments"]
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = req.get("params");
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let args = params
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or(serde_json::json!({}));

            if name == "toolguard_validate" {
                let target_tool = args
                    .get("tool_name")
                    .and_then(|t| t.as_str())
                    .unwrap_or("target_tool");
                let target_schema = args.get("schema").cloned().unwrap_or(serde_json::json!({}));
                let target_args = args
                    .get("arguments")
                    .cloned()
                    .unwrap_or(serde_json::json!({}));
                let call_mode_str = args
                    .get("mode")
                    .and_then(|m| m.as_str())
                    .unwrap_or("lenient");
                let call_mode = match call_mode_str {
                    "strict" => CoercionMode::Strict,
                    "report-only" => CoercionMode::ReportOnly,
                    _ => default_mode,
                };

                let custom_guard = ToolGuard::new(ToolGuardConfig {
                    default_mode: call_mode,
                    allow_unregistered_tools: false,
                    ..Default::default()
                });
                let _ = custom_guard.register_tool(ToolDefinition {
                    name: target_tool.to_string(),
                    description: None,
                    input_schema: target_schema,
                    is_destructive: false,
                });

                let verdict = custom_guard.guard_call(target_tool, target_args, None);

                let (content_text, is_error) = match verdict {
                    GuardVerdict::Pass {
                        arguments,
                        flags,
                        latency_us,
                    } => {
                        let msg = serde_json::json!({
                            "status": "pass",
                            "arguments": arguments,
                            "coercions_applied": flags,
                            "latency_us": latency_us
                        });
                        (
                            serde_json::to_string_pretty(&msg).unwrap_or_default(),
                            false,
                        )
                    }
                    GuardVerdict::Reject {
                        error_message,
                        validation_errors,
                        policy_violation,
                        latency_us,
                    } => {
                        let msg = serde_json::json!({
                            "status": "reject",
                            "model_correction_prompt": error_message,
                            "validation_errors": validation_errors,
                            "policy_violation": policy_violation,
                            "latency_us": latency_us
                        });
                        (serde_json::to_string_pretty(&msg).unwrap_or_default(), true)
                    }
                };

                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {
                                "type": "text",
                                "text": content_text
                            }
                        ],
                        "isError": is_error
                    }
                }))
            } else {
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32601,
                        "message": format!("Unknown tool: {}", name)
                    }
                }))
            }
        }
        _ => id.map(|id_val| {
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {}", method)
                }
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_tools_list_declares_toolguard_validate_with_hints() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list"
        });
        let resp = handle_mcp_request(&req, CoercionMode::Lenient)
            .expect("Expected response for tools/list");
        let tools = resp["result"]["tools"]
            .as_array()
            .expect("Tools must be an array");
        assert_eq!(tools.len(), 1);

        let tool = &tools[0];
        assert_eq!(tool["name"], "toolguard_validate");

        // Assert all four OpenAI / MCP hints are present and strictly boolean
        assert_eq!(tool["readOnlyHint"], true);
        assert_eq!(tool["destructiveHint"], false);
        assert_eq!(tool["idempotentHint"], true);
        assert_eq!(tool["openWorldHint"], false);

        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
        assert_eq!(tool["annotations"]["idempotentHint"], true);
        assert_eq!(tool["annotations"]["openWorldHint"], false);
    }

    #[test]
    fn test_toolguard_validate_call_success_coercion() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": "test-call-1",
            "method": "tools/call",
            "params": {
                "name": "toolguard_validate",
                "arguments": {
                    "tool_name": "search_db",
                    "schema": {
                        "type": "object",
                        "properties": {
                            "limit": { "type": "integer" },
                            "dry_run": { "type": "boolean" }
                        },
                        "required": ["limit"]
                    },
                    "arguments": {
                        "limit": "50",
                        "dry_run": "true"
                    },
                    "mode": "lenient"
                }
            }
        });

        let resp = handle_mcp_request(&req, CoercionMode::Lenient).expect("Expected response");
        assert_eq!(resp["result"]["isError"], false);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"status\": \"pass\""));
        assert!(text.contains("\"limit\": 50"));
        assert!(text.contains("\"dry_run\": true"));
    }

    #[test]
    fn test_toolguard_validate_call_rejection_diff() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": "test-call-2",
            "method": "tools/call",
            "params": {
                "name": "toolguard_validate",
                "arguments": {
                    "tool_name": "search_db",
                    "schema": {
                        "type": "object",
                        "properties": {
                            "limit": { "type": "integer" }
                        },
                        "required": ["limit"]
                    },
                    "arguments": {
                        "invalid_field": 123
                    },
                    "mode": "strict"
                }
            }
        });

        let resp = handle_mcp_request(&req, CoercionMode::Strict).expect("Expected response");
        assert_eq!(resp["result"]["isError"], true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"status\": \"reject\""));
        assert!(text.contains("model_correction_prompt"));
    }

    #[test]
    fn test_toolguard_unknown_tool_call() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "non_existent_tool",
                "arguments": {}
            }
        });

        let resp = handle_mcp_request(&req, CoercionMode::Lenient).expect("Expected response");
        assert_eq!(resp["error"]["code"], -32601);
    }
}
