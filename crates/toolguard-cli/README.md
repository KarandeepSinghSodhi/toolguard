# toolguard

[![Crates.io](https://img.shields.io/crates/v/toolguard.svg)](https://crates.io/crates/toolguard)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/KarandeepSinghSodhi/toolguard)

CLI and transparent MCP proxy for ToolGuard: validating and auto-repairing LLM tool calls with sub-50µs latency.

## Installation

```bash
cargo install toolguard
```

Or download prebuilt standalone binaries for Linux, macOS, and Windows from [GitHub Releases](https://github.com/KarandeepSinghSodhi/toolguard/releases).

## Commands

### 1. Transparent MCP Proxy (`mcp-proxy`)

Wrap any existing MCP server to inspect, validate, and auto-repair `tools/call` invocations on the fly:

```bash
# Wrap PostgreSQL MCP server
toolguard mcp-proxy --mode lenient -- npx -y @modelcontextprotocol/server-postgres postgresql://localhost/db

# Wrap Filesystem MCP server in strict mode with JSONL logging
toolguard mcp-proxy --mode strict --log-file guard.jsonl -- npx -y @modelcontextprotocol/server-filesystem /path/to/dir
```

### 2. Manual Schema Checking (`check`)

Test and inspect schema coercions offline against an argument JSON:

```bash
toolguard check schema.json args.json --mode lenient --format json
```

### 3. Benchmark Suite (`bench`)

Evaluate ToolGuard's repair and rejection accuracy and measure p50/p95 latency over a directory of schemas and mutated test cases:

```bash
toolguard bench --corpus-dir corpus/
```

## Options

- `--mode <strict|lenient|report-only>`: Coercion policy (default: `lenient`)
- `--max-repeats <N>`: Consecutive repeat threshold before rejection (default: `3`)
- `--log-file <PATH>`: Optional JSONL path to log every guarded tool call and audit flag

## License

Licensed under either [MIT](https://opensource.org/licenses/MIT) or [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0).
