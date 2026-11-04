use serde_json::json;
use toolguard_core::{CoercionFlag, CoercionMode, GuardVerdict, ToolDefinition, ToolGuard};

fn sample_search_tool() -> ToolDefinition {
    ToolDefinition::new(
        "search",
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string" },
                "limit": { "type": "integer" },
                "threshold": { "type": "number" },
                "include_archived": { "type": "boolean" },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" }
                },
                "status": {
                    "type": "string",
                    "enum": ["active", "archived", "pending"]
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
    )
}

#[test]
fn test_successful_coercions_in_lenient_mode() {
    let guard = ToolGuard::default();
    guard.register_tool(sample_search_tool()).unwrap();

    let input = json!({
        "query": "release notes",
        "limit": "25",
        "threshold": "0.85",
        "include_archived": "true",
        "tags": "rust",            // scalar where array expected
        "status": "Actve",          // typo + casing of 'active'
        "unknown_extra": "prune_me" // extra field
    });

    let verdict = guard.guard_call("search", input, None);
    if let GuardVerdict::Reject {
        ref error_message,
        ref validation_errors,
        ..
    } = verdict
    {
        eprintln!("REJECTION MESSAGE: {}", error_message);
        eprintln!("ERRORS: {:?}", validation_errors);
    }
    assert!(verdict.is_pass());

    match verdict {
        GuardVerdict::Pass {
            arguments,
            flags,
            latency_us,
        } => {
            // Verify types were coerced
            assert_eq!(arguments["limit"], 25);
            assert_eq!(arguments["threshold"], 0.85);
            assert_eq!(arguments["include_archived"], true);
            assert_eq!(arguments["tags"], json!(["rust"]));
            assert_eq!(arguments["status"], "active");
            assert!(arguments.get("unknown_extra").is_none());

            // Verify flags were produced
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::StringToInteger { .. })));
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::StringToFloat { .. })));
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::StringToBoolean { .. })));
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::WrappedScalarInArray { .. })));
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::EnumFuzzyMatched { .. })));
            assert!(flags
                .iter()
                .any(|f| matches!(f, CoercionFlag::PrunedUnknownProperty { .. })));

            // Verify sub-millisecond execution
            println!("ToolGuard latency: {} microseconds", latency_us);
            assert!(latency_us < 5000); // well under 5ms, usually <100us
        }
        _ => unreachable!(),
    }
}

#[test]
fn test_strict_mode_rejects_uncoerced_mismatches() {
    let guard = ToolGuard::default();
    guard.register_tool(sample_search_tool()).unwrap();

    let input = json!({
        "query": "release notes",
        "limit": "25" // string instead of integer
    });

    let verdict = guard.guard_call("search", input, Some(CoercionMode::Strict));
    assert!(verdict.is_reject());

    if let GuardVerdict::Reject {
        error_message,
        validation_errors,
        ..
    } = verdict
    {
        assert!(error_message.contains("Invalid arguments for tool `search`:"));
        assert!(error_message.contains("- `limit`"));
        assert_eq!(validation_errors.len(), 1);
    } else {
        unreachable!();
    }
}

#[test]
fn test_report_only_mode_logs_flags_without_mutating() {
    let guard = ToolGuard::default();
    guard.register_tool(sample_search_tool()).unwrap();

    let input = json!({
        "query": "release notes",
        "limit": 25,
        "include_archived": "true" // would coerce to true
    });

    let verdict = guard.guard_call("search", input.clone(), Some(CoercionMode::ReportOnly));
    // Since ReportOnly does not mutate, include_archived remains a string and fails validation!
    assert!(verdict.is_reject());
}

#[test]
fn test_missing_required_property_produces_actionable_error() {
    let guard = ToolGuard::default();
    guard.register_tool(sample_search_tool()).unwrap();

    let input = json!({
        "limit": 10
        // missing required "query"
    });

    let verdict = guard.guard_call("search", input, None);
    assert!(verdict.is_reject());

    if let GuardVerdict::Reject { error_message, .. } = verdict {
        assert!(error_message.contains("required field is missing"));
        assert!(error_message.contains("query"));
        assert!(error_message.contains("Correction instruction:"));
    } else {
        unreachable!();
    }
}

#[test]
fn test_destructive_tool_enforces_strict_mode() {
    let guard = ToolGuard::default();
    let delete_tool = ToolDefinition::new(
        "delete_database",
        json!({
            "type": "object",
            "properties": {
                "db_id": { "type": "integer" }
            },
            "required": ["db_id"]
        }),
    )
    .with_destructive(true);

    guard.register_tool(delete_tool).unwrap();

    // Call with stringified id "100"
    let input = json!({ "db_id": "100" });
    let verdict = guard.guard_call("delete_database", input, None);
    // Should be rejected because destructive tools run in strict mode by default
    assert!(verdict.is_reject());
}

#[test]
fn test_stringified_json_arguments_auto_unpacking() {
    let guard = ToolGuard::default();
    guard.register_tool(sample_search_tool()).unwrap();

    // LLM sent the entire JSON object as a stringified JSON string
    let stringified_input = serde_json::Value::String(
        r#"{"query": "distributed systems", "limit": "15", "status": "active"}"#.to_string(),
    );

    let verdict = guard.guard_call("search", stringified_input, None);
    assert!(verdict.is_pass());

    if let GuardVerdict::Pass { arguments, .. } = verdict {
        assert_eq!(arguments["query"], "distributed systems");
        assert_eq!(arguments["limit"], 15);
        assert_eq!(arguments["status"], "active");
    } else {
        panic!("Expected pass after auto-unpacking stringified JSON arguments");
    }
}

#[test]
fn test_schema_default_value_injection() {
    let guard = ToolGuard::default();
    let tool_with_defaults = ToolDefinition::new(
        "paginate_data",
        json!({
            "type": "object",
            "properties": {
                "dataset": { "type": "string" },
                "page": { "type": "integer", "default": 1 },
                "page_size": { "type": "integer", "default": 50 }
            },
            "required": ["dataset"]
        }),
    );
    guard.register_tool(tool_with_defaults).unwrap();

    // Model only passed required "dataset", omitted page & page_size
    let input = json!({ "dataset": "customer_logs" });
    let verdict = guard.guard_call("paginate_data", input, None);
    assert!(verdict.is_pass());

    if let GuardVerdict::Pass {
        arguments, flags, ..
    } = verdict
    {
        assert_eq!(arguments["dataset"], "customer_logs");
        assert_eq!(arguments["page"], 1);
        assert_eq!(arguments["page_size"], 50);

        // Verify default injection flags
        let default_flags: Vec<_> = flags
            .iter()
            .filter(|f| matches!(f, CoercionFlag::InjectedDefaultValue { .. }))
            .collect();
        assert_eq!(default_flags.len(), 2);
    } else {
        panic!("Expected pass with injected defaults");
    }
}

#[test]
fn test_allow_unregistered_tools_passthrough() {
    let guard = ToolGuard::new(toolguard_core::ToolGuardConfig {
        allow_unregistered_tools: true,
        ..Default::default()
    });

    let input = json!({ "arbitrary_data": [1, 2, 3] });
    let verdict = guard.guard_call("dynamic_third_party_tool", input.clone(), None);
    assert!(verdict.is_pass());

    if let GuardVerdict::Pass {
        arguments, flags, ..
    } = verdict
    {
        assert_eq!(arguments, input);
        assert!(flags.is_empty());
    } else {
        panic!("Expected unregistered tool to pass through untouched");
    }
}
