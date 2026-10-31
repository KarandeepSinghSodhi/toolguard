use crate::types::ValidationErrorDetail;

/// Renders schema validation errors into concise, high-recovery prompt strings for LLMs.
pub struct ErrorRenderer;

impl ErrorRenderer {
    /// Renders a list of validation errors into an actionable model-readable rejection string.
    pub fn render(tool_name: &str, errors: &[ValidationErrorDetail]) -> String {
        let mut output = format!("Invalid arguments for tool `{tool_name}`:\n");

        for err in errors {
            let field = &err.path;
            let msg = &err.message;

            // Check if error is about a missing required property
            if msg.contains("required") {
                if let Some(prop) = extract_missing_property_name(msg) {
                    let full_path = if field == "root" || field.is_empty() {
                        prop
                    } else if field.ends_with(&prop) {
                        field.clone()
                    } else {
                        format!("{field}.{prop}")
                    };
                    output.push_str(&format!("- `{full_path}`: required field is missing.\n"));
                    continue;
                }
            }

            // Check if expected and got are available
            match (&err.expected, &err.got) {
                (Some(exp), Some(got)) => {
                    output.push_str(&format!("- `{field}`: expected {exp}, got {got}.\n"));
                }
                (Some(exp), None) => {
                    output.push_str(&format!("- `{field}`: expected {exp} ({msg}).\n"));
                }
                (None, Some(got)) => {
                    output.push_str(&format!("- `{field}`: invalid value {got} ({msg}).\n"));
                }
                (None, None) => {
                    output.push_str(&format!("- `{field}`: {msg}.\n"));
                }
            }
        }

        output.push_str("Correction instruction: Resend tool call with corrected parameters. Do not alter other valid fields.");
        output
    }

    /// Renders a policy rejection (e.g. repeated call loop detected or rate limit exceeded).
    pub fn render_policy_rejection(tool_name: &str, reason: &str) -> String {
        format!(
            "Tool call to `{tool_name}` was rejected by safety policy: {reason}.\n\
             Please evaluate your previous steps and choose a different tool or modify your approach."
        )
    }
}

fn extract_missing_property_name(message: &str) -> Option<String> {
    // jsonschema often formats: '"some_field" is a required property'
    if let Some(start) = message.find('"') {
        if let Some(end) = message[start + 1..].find('"') {
            return Some(message[start + 1..start + 1 + end].to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_render_model_readable_error() {
        let errors = vec![
            ValidationErrorDetail {
                path: "limit".to_string(),
                message: "is not of type \"integer\"".to_string(),
                expected: Some("integer".to_string()),
                got: Some(json!("ten")),
            },
            ValidationErrorDetail {
                path: "filters.date".to_string(),
                message: "\"date\" is a required property".to_string(),
                expected: None,
                got: None,
            },
        ];

        let rendered = ErrorRenderer::render("search", &errors);
        assert!(rendered.contains("Invalid arguments for tool `search`:"));
        assert!(rendered.contains("- `limit`: expected integer, got \"ten\"."));
        assert!(rendered.contains("- `filters.date`: required field is missing."));
        assert!(rendered.contains("Correction instruction:"));
    }
}
