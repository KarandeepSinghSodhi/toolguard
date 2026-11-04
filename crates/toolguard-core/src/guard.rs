use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;

use crate::coercer::{Coercer, CoercionPolicy};
use crate::error_renderer::ErrorRenderer;
use crate::policy::{PolicyConfig, PolicyEngine};
use crate::registry::SchemaRegistry;
use crate::telemetry::{TelemetryConfig, TelemetryManager};
use crate::types::{CoercionMode, GuardVerdict, ToolDefinition, ValidationErrorDetail};

/// Configuration builder for initializing a `ToolGuard` instance.
#[derive(Debug, Clone, Default)]
pub struct ToolGuardConfig {
    pub default_mode: CoercionMode,
    pub coercion_policy: CoercionPolicy,
    pub policy_config: PolicyConfig,
    pub telemetry_config: TelemetryConfig,
    /// When true, calls to tools not yet in the schema registry pass through untouched instead of rejecting.
    /// Useful for proxies intercepting traffic before tools/list has been observed.
    pub allow_unregistered_tools: bool,
}

/// The primary ToolGuard facade that validates and protects agent tool calls.
pub struct ToolGuard {
    registry: Arc<SchemaRegistry>,
    coercer: Coercer,
    policy: PolicyEngine,
    telemetry: TelemetryManager,
    default_mode: CoercionMode,
    allow_unregistered_tools: bool,
}

impl Default for ToolGuard {
    fn default() -> Self {
        Self::new(ToolGuardConfig::default())
    }
}

impl ToolGuard {
    /// Creates a new `ToolGuard` instance with specified configuration.
    pub fn new(config: ToolGuardConfig) -> Self {
        Self {
            registry: Arc::new(SchemaRegistry::new()),
            coercer: Coercer::new(config.coercion_policy),
            policy: PolicyEngine::new(config.policy_config),
            telemetry: TelemetryManager::new(config.telemetry_config),
            default_mode: config.default_mode,
            allow_unregistered_tools: config.allow_unregistered_tools,
        }
    }

    /// Access the underlying schema registry.
    pub fn registry(&self) -> &SchemaRegistry {
        &self.registry
    }

    /// Register a tool definition.
    pub fn register_tool(&self, tool: ToolDefinition) -> Result<(), String> {
        self.registry.register(tool).map_err(|e| e.to_string())
    }

    /// Evaluates and guards a tool call.
    ///
    /// Validates the arguments against the tool's registered JSON schema, applies safe
    /// coercions if enabled, checks safety policies (such as loop detection), and emits telemetry.
    pub fn guard_call(
        &self,
        tool_name: &str,
        mut arguments: Value,
        mode_override: Option<CoercionMode>,
    ) -> GuardVerdict {
        let start_time = Instant::now();

        // 0. Auto-unpack stringified JSON arguments (common LLM failure mode)
        if let Value::String(ref raw_json) = arguments {
            if let Ok(parsed) = serde_json::from_str::<Value>(raw_json) {
                if parsed.is_object() {
                    arguments = parsed;
                }
            }
        }

        // 1. Check if tool is registered
        let validator = match self.registry.get_validator(tool_name) {
            Ok(v) => v,
            Err(_) => {
                let latency_us = start_time.elapsed().as_micros() as u64;
                if self.allow_unregistered_tools {
                    let verdict = GuardVerdict::Pass {
                        arguments: arguments.clone(),
                        flags: Vec::new(),
                        latency_us,
                    };
                    self.telemetry.record_call(tool_name, &verdict);
                    return verdict;
                }
                let verdict = GuardVerdict::Reject {
                    error_message: format!(
                        "Tool `{tool_name}` is not registered. Available tools: [{}]",
                        self.registry.list_tools().join(", ")
                    ),
                    validation_errors: vec![ValidationErrorDetail {
                        path: "root".to_string(),
                        message: format!("Tool '{tool_name}' not found"),
                        expected: None,
                        got: None,
                    }],
                    policy_violation: None,
                    latency_us,
                };
                self.telemetry.record_call(tool_name, &verdict);
                return verdict;
            }
        };

        // 2. Policy evaluation (loop detection, budget checks)
        if let Err(policy_err) = self.policy.check_call(tool_name, &arguments) {
            let latency_us = start_time.elapsed().as_micros() as u64;
            let error_message = ErrorRenderer::render_policy_rejection(tool_name, &policy_err);
            let verdict = GuardVerdict::Reject {
                error_message,
                validation_errors: Vec::new(),
                policy_violation: Some(policy_err),
                latency_us,
            };
            self.telemetry.record_call(tool_name, &verdict);
            return verdict;
        }

        // 3. Determine active coercion mode
        let tool_def = self.registry.get_definition(tool_name).ok();
        let is_destructive = tool_def.map(|d| d.is_destructive).unwrap_or(false);

        let active_mode = if let Some(m) = mode_override {
            m
        } else if self
            .policy
            .should_enforce_strict_for_destructive(is_destructive)
        {
            CoercionMode::Strict
        } else {
            self.default_mode
        };

        // 4. Coerce arguments
        let (coerced_args, flags) =
            self.coercer
                .coerce(validator.raw_schema(), &arguments, active_mode);

        // 5. Validate coerced arguments
        let verdict = match validator.validate(&coerced_args) {
            Ok(()) => {
                let latency_us = start_time.elapsed().as_micros() as u64;
                GuardVerdict::Pass {
                    arguments: coerced_args,
                    flags,
                    latency_us,
                }
            }
            Err(validation_errors) => {
                let latency_us = start_time.elapsed().as_micros() as u64;
                let error_message = ErrorRenderer::render(tool_name, &validation_errors);
                GuardVerdict::Reject {
                    error_message,
                    validation_errors,
                    policy_violation: None,
                    latency_us,
                }
            }
        };

        // 6. Record telemetry and return
        self.telemetry.record_call(tool_name, &verdict);
        verdict
    }
}
