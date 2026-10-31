use serde::{Deserialize, Serialize};
use std::fmt;

use crate::flags::CoercionFlag;

/// Coercion strategy applied when validating tool call arguments against schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CoercionMode {
    /// Zero mutations allowed. Pure validation.
    Strict,
    /// Safe, non-destructive mutations allowed (e.g. "3" -> 3, scalar -> [scalar], case-normalization).
    #[default]
    Lenient,
    /// Arguments are evaluated for potential coercions and flags are generated, but inputs are passed as-is.
    ReportOnly,
}

impl fmt::Display for CoercionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoercionMode::Strict => write!(f, "strict"),
            CoercionMode::Lenient => write!(f, "lenient"),
            CoercionMode::ReportOnly => write!(f, "report-only"),
        }
    }
}

/// Metadata and JSON Schema definition for a tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    /// Unique name of the tool (e.g., "search_database", "write_file").
    pub name: String,
    /// Human-readable description of what the tool does.
    pub description: Option<String>,
    /// JSON Schema Draft 7 or 2020-12 representing expected input arguments.
    pub input_schema: serde_json::Value,
    /// If true, calls to this tool default to `CoercionMode::Strict` unless explicitly overridden.
    #[serde(default)]
    pub is_destructive: bool,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, input_schema: serde_json::Value) -> Self {
        Self {
            name: name.into(),
            description: None,
            input_schema,
            is_destructive: false,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_destructive(mut self, is_destructive: bool) -> Self {
        self.is_destructive = is_destructive;
        self
    }
}

/// Granular detail describing a single schema validation failure.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidationErrorDetail {
    /// Dot-separated or slash-separated path to the offending field (e.g. "limit" or "filters.date").
    pub path: String,
    /// Human-readable explanation of why this property failed validation.
    pub message: String,
    /// Expected type or constraint if determinable (e.g., "integer", "boolean", "enum").
    pub expected: Option<String>,
    /// Actual value received from the model.
    pub got: Option<serde_json::Value>,
}

/// Result returned after evaluating a tool call through ToolGuard.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GuardVerdict {
    /// Tool call is valid (or successfully coerced). Safe to forward to the tool server.
    Pass {
        /// The validated (and possibly coerced) arguments.
        arguments: serde_json::Value,
        /// Audit trail of safe coercions applied to the input payload.
        flags: Vec<CoercionFlag>,
        /// Overhead introduced by ToolGuard in microseconds.
        latency_us: u64,
    },
    /// Tool call failed schema validation or policy check. Short-circuits execution.
    Reject {
        /// Concise, actionable prompt designed for the LLM to self-correct on the next turn.
        error_message: String,
        /// Low-level schema errors for debugging/logging.
        validation_errors: Vec<ValidationErrorDetail>,
        /// Reason if rejection was caused by a policy (e.g. loop detection, rate limit).
        policy_violation: Option<String>,
        /// Overhead in microseconds.
        latency_us: u64,
    },
}

impl GuardVerdict {
    pub fn is_pass(&self) -> bool {
        matches!(self, GuardVerdict::Pass { .. })
    }

    pub fn is_reject(&self) -> bool {
        matches!(self, GuardVerdict::Reject { .. })
    }

    pub fn arguments(&self) -> Option<&serde_json::Value> {
        match self {
            GuardVerdict::Pass { arguments, .. } => Some(arguments),
            GuardVerdict::Reject { .. } => None,
        }
    }

    pub fn flags(&self) -> &[CoercionFlag] {
        match self {
            GuardVerdict::Pass { flags, .. } => flags.as_slice(),
            GuardVerdict::Reject { .. } => &[],
        }
    }

    pub fn error_message(&self) -> Option<&str> {
        match self {
            GuardVerdict::Pass { .. } => None,
            GuardVerdict::Reject { error_message, .. } => Some(error_message.as_str()),
        }
    }
}
