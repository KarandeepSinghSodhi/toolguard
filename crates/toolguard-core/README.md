# toolguard-core

[![Crates.io](https://img.shields.io/crates/v/toolguard-core.svg)](https://crates.io/crates/toolguard-core)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/KarandeepSinghSodhi/toolguard)

Core validation, safe rule-based coercion, and model-readable error rendering for LLM tool calls.

Part of the [ToolGuard](https://github.com/KarandeepSinghSodhi/toolguard) workspace.

## Key Capabilities

- **Safe Coercion Engine**: Automatically repairs harmless type mismatches from LLMs:
  - String to numeric literal (`"25"` -> `25`)
  - String to boolean (`"true"` -> `true`)
  - Scalar to single-element array (`"single"` -> `["single"]`)
  - Enum case normalization and Levenshtein typo matching (`"Actve"` -> `"active"`)
  - Default value injection and unknown property pruning
- **Safety Policy**: Automatically forces `Strict` mode on tools flagged `destructive` (e.g. database deletes, API updates).
- **Model-Readable Errors**: Converts low-level JSON schema errors into compact, actionable feedback for the model's next turn.
- **Precompiled Schema Cache**: Thread-safe schema registry built on `jsonschema` for sub-50µs per-call latency.
- **OpenTelemetry & Zero-Cost Logging**: Conforms to OpenTelemetry GenAI semantic conventions with zero-dependency fallback JSONL logs.

## Quickstart

Add to your `Cargo.toml`:

```toml
[dependencies]
toolguard-core = "0.1.0"
serde_json = "1.0"
```

```rust
use toolguard_core::{Guard, CoercionMode, ToolDefinition};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut guard = Guard::new(CoercionMode::Lenient);

    let schema = json!({
        "type": "object",
        "properties": {
            "limit": { "type": "integer", "minimum": 1, "maximum": 50 },
            "status": { "type": "string", "enum": ["active", "pending", "archived"] }
        },
        "required": ["limit", "status"]
    });

    guard.register_tool(ToolDefinition {
        name: "list_items".into(),
        description: Some("Query items with filter and limit".into()),
        input_schema: schema,
        destructive: false,
    })?;

    // Coerces string "25" -> integer 25 and fuzzy matches "Actve" -> "active"
    let raw_args = json!({ "limit": "25", "status": "Actve" });
    let verdict = guard.check("list_items", &raw_args)?;

    println!("Verdict: {:?}", verdict);
    Ok(())
}
```

## License

Licensed under either [MIT](https://opensource.org/licenses/MIT) or [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0).
