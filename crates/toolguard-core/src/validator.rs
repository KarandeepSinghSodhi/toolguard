use jsonschema::Validator;
use serde_json::Value;
use std::sync::Arc;
use thiserror::Error;

use crate::types::ValidationErrorDetail;

#[derive(Error, Debug)]
pub enum SchemaError {
    #[error("Failed to compile JSON Schema: {0}")]
    CompilationFailed(String),
}

/// A pre-compiled JSON Schema validator that can evaluate input instances.
#[derive(Clone)]
pub struct CompiledValidator {
    inner: Arc<Validator>,
    raw_schema: Value,
}

impl CompiledValidator {
    /// Compiles a raw JSON Schema Value into an optimized validator.
    pub fn compile(schema: Value) -> Result<Self, SchemaError> {
        let validator = jsonschema::validator_for(&schema)
            .map_err(|e| SchemaError::CompilationFailed(e.to_string()))?;

        Ok(Self {
            inner: Arc::new(validator),
            raw_schema: schema,
        })
    }

    pub fn raw_schema(&self) -> &Value {
        &self.raw_schema
    }

    /// Evaluates `instance` against the compiled schema.
    /// Returns `Ok(())` if fully valid, or `Err(Vec<ValidationErrorDetail>)` if invalid.
    pub fn validate(&self, instance: &Value) -> Result<(), Vec<ValidationErrorDetail>> {
        let mut errors = Vec::new();

        for error in self.inner.iter_errors(instance) {
            let instance_path = error.instance_path().to_string();
            let clean_path = format_json_pointer_path(&instance_path);

            let expected = extract_expected_from_schema(&self.raw_schema, &clean_path);

            let got = extract_value_at_path(instance, &clean_path);

            errors.push(ValidationErrorDetail {
                path: clean_path,
                message: error.to_string(),
                expected,
                got,
            });
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Formats a JSON pointer (like "/filters/date" or "/0") to a standard dot/index path (like "filters.date" or "[0]").
pub fn format_json_pointer_path(pointer: &str) -> String {
    if pointer.is_empty() || pointer == "/" {
        return "root".to_string();
    }

    let segments: Vec<&str> = pointer.split('/').filter(|s| !s.is_empty()).collect();

    let mut result = String::new();
    for seg in segments {
        if seg.chars().all(|c| c.is_ascii_digit()) {
            result.push_str(&format!("[{seg}]"));
        } else {
            if !result.is_empty() && !result.ends_with(']') {
                result.push('.');
            }
            result.push_str(seg);
        }
    }

    if result.is_empty() {
        "root".to_string()
    } else {
        result
    }
}

fn extract_expected_from_schema(schema: &Value, path: &str) -> Option<String> {
    if path == "root" {
        return schema
            .get("type")
            .and_then(|t| t.as_str())
            .map(|s| s.to_string());
    }

    let mut current_schema = schema;
    for part in path.split('.') {
        if let Some(props) = current_schema.get("properties") {
            if let Some(child) = props.get(part) {
                current_schema = child;
                continue;
            }
        }
        return None;
    }

    if let Some(enum_vals) = current_schema.get("enum").and_then(|e| e.as_array()) {
        let opts: Vec<String> = enum_vals.iter().map(|v| v.to_string()).collect();
        return Some(format!("one of [{}]", opts.join(", ")));
    }

    if let Some(t) = current_schema.get("type").and_then(|t| t.as_str()) {
        return Some(t.to_string());
    }

    None
}

fn extract_value_at_path(instance: &Value, path: &str) -> Option<Value> {
    if path == "root" {
        return Some(instance.clone());
    }

    let mut current = instance;
    for part in path.split('.') {
        if let Some(obj) = current.as_object() {
            if let Some(child) = obj.get(part) {
                current = child;
                continue;
            }
        }
        return None;
    }

    Some(current.clone())
}
