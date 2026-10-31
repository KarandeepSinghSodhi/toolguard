# Multi-stage build for minimal production image
FROM rust:1.80-slim as builder
WORKDIR /app
COPY . .
RUN cargo build --release --bin toolguard

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/toolguard /usr/local/bin/toolguard

LABEL org.opencontainers.image.title="toolguard"
LABEL org.opencontainers.image.description="Sub-50µs guard and MCP proxy that repairs LLM tool calls and outputs model-readable errors"
LABEL org.opencontainers.image.source="https://github.com/KarandeepSinghSodhi/toolguard"
LABEL org.opencontainers.image.licenses="MIT OR Apache-2.0"

ENTRYPOINT ["toolguard"]
CMD ["serve"]
