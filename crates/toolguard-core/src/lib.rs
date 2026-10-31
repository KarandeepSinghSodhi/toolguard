//! # ToolGuard Core
//!
//! `toolguard-core` is a lightweight, framework-agnostic guard designed to sit at the
//! tool-call boundary of LLM agents.
//!
//! It provides:
//! - Pre-compiled JSON Schema validation.
//! - Deterministic, non-destructive argument coercion (numeric strings -> numbers, enum typo matching, etc.).
//! - Concise, model-readable error formatting for instant LLM self-correction.
//! - Policy hooks for infinite tool-loop detection and budget tracking.
//! - OpenTelemetry GenAI semantic conventions and structured audit logs.

pub mod coercer;
pub mod error_renderer;
pub mod flags;
pub mod guard;
pub mod policy;
pub mod registry;
pub mod telemetry;
pub mod types;
pub mod validator;

pub use coercer::{Coercer, CoercionPolicy};
pub use error_renderer::ErrorRenderer;
pub use flags::CoercionFlag;
pub use guard::{ToolGuard, ToolGuardConfig};
pub use policy::{PolicyConfig, PolicyEngine};
pub use registry::{RegistryError, SchemaRegistry};
pub use telemetry::{TelemetryConfig, TelemetryManager};
pub use types::{CoercionMode, GuardVerdict, ToolDefinition, ValidationErrorDetail};
pub use validator::CompiledValidator;
