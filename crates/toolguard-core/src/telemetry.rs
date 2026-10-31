use chrono::Utc;
use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::types::GuardVerdict;

/// Configuration for ToolGuard telemetry and audit logging.
#[derive(Debug, Clone)]
pub struct TelemetryConfig {
    /// Whether to emit OpenTelemetry GenAI semantic attributes via `tracing`.
    pub enable_tracing: bool,
    /// Optional file path for structured JSONL logging.
    pub jsonl_log_path: Option<PathBuf>,
    /// Whether to include raw arguments in telemetry. OFF by default for privacy/security.
    pub capture_content: bool,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enable_tracing: true,
            jsonl_log_path: None,
            capture_content: false,
        }
    }
}

/// A structured log record written to JSONL for each guarded tool call.
#[derive(Debug, Serialize)]
pub struct ToolCallRecord {
    pub timestamp: String,
    pub tool_name: String,
    pub outcome: &'static str,
    pub coercion_count: usize,
    pub coercion_flags: Vec<String>,
    pub validation_errors_count: usize,
    pub latency_us: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy_violation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<serde_json::Value>,
}

/// Handles logging and OTel telemetry generation for guarded tool calls.
pub struct TelemetryManager {
    config: TelemetryConfig,
    file_writer: Option<Mutex<std::fs::File>>,
}

impl TelemetryManager {
    pub fn new(config: TelemetryConfig) -> Self {
        let file_writer = config.jsonl_log_path.as_ref().and_then(|path| {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map(Mutex::new)
                .ok()
        });

        Self {
            config,
            file_writer,
        }
    }

    /// Records the outcome of a guarded call across tracing and JSONL logs.
    pub fn record_call(&self, tool_name: &str, verdict: &GuardVerdict) {
        let (outcome, coercion_count, coercion_flags, val_err_count, policy_violation, raw_args) =
            match verdict {
                GuardVerdict::Pass {
                    arguments,
                    flags,
                    ..
                } => {
                    let flag_strings: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
                    (
                        if flags.is_empty() {
                            "passed"
                        } else {
                            "coerced"
                        },
                        flags.len(),
                        flag_strings,
                        0,
                        None,
                        if self.config.capture_content {
                            Some(arguments.clone())
                        } else {
                            None
                        },
                    )
                }
                GuardVerdict::Reject {
                    validation_errors,
                    policy_violation,
                    ..
                } => (
                    "rejected",
                    0,
                    Vec::new(),
                    validation_errors.len(),
                    policy_violation.clone(),
                    None,
                ),
            };

        let latency_us = match verdict {
            GuardVerdict::Pass { latency_us, .. } => *latency_us,
            GuardVerdict::Reject { latency_us, .. } => *latency_us,
        };

        // 1. OpenTelemetry GenAI Semantic Convention tracing
        if self.config.enable_tracing {
            tracing::info!(
                target: "toolguard",
                tool_name = %tool_name,
                outcome = %outcome,
                coercion_count = %coercion_count,
                validation_errors = %val_err_count,
                latency_us = %latency_us,
                "Tool call guarded"
            );
        }

        // 2. Structured JSONL logging
        if let Some(ref lock) = self.file_writer {
            let record = ToolCallRecord {
                timestamp: Utc::now().to_rfc3339(),
                tool_name: tool_name.to_string(),
                outcome,
                coercion_count,
                coercion_flags,
                validation_errors_count: val_err_count,
                latency_us,
                policy_violation,
                arguments: raw_args,
            };

            if let Ok(mut file) = lock.lock() {
                if let Ok(serialized) = serde_json::to_string(&record) {
                    let _ = writeln!(file, "{}", serialized);
                }
            }
        }
    }
}
