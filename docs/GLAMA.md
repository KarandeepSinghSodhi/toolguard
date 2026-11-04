# Glama Listing Guide for ToolGuard

Public Directory Page: [glama.ai/mcp/servers/KarandeepSinghSodhi/toolguard](https://glama.ai/mcp/servers/KarandeepSinghSodhi/toolguard)

## Submitting to Glama

1. Open **[glama.ai/mcp/servers](https://glama.ai/mcp/servers)**.
2. Sign in with GitHub (`KarandeepSinghSodhi`).
3. Click **Add MCP Server**.
4. Enter the GitHub repository URL: `https://github.com/KarandeepSinghSodhi/toolguard`.

## Glama Dockerfile & Build Settings

When prompted in the Admin/Dockerfile form on Glama:

| Field | Value |
|---|---|
| **Repository** | `https://github.com/KarandeepSinghSodhi/toolguard` |
| **Build steps** | `["cargo build --release --bin toolguard"]` |
| **CMD arguments** | `["target/release/toolguard", "serve"]` |
| **Pinned commit** | *leave empty (uses `main`)* |
| **Environment variables** | *none required* |

## How ToolGuard Answers Introspection

ToolGuard natively supports the Model Context Protocol over stdio:
- Handles `initialize` returning `serverInfo` and capability metadata.
- Handles `notifications/initialized`.
- Handles `tools/list` advertising `toolguard_validate` with full OpenAI & MCP hints (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`).
- Handles `tools/call` for live argument validation and safe coercion.

Once the build finishes on Glama, your server score badge will automatically update from `pending` to an **A-grade** quality score.
