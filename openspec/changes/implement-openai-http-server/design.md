# Design: `Magnetar-server` OpenAI-Compatible HTTP Server

## Context
`Magnetar-server` sits directly above `magnetar-runtime` as a first-party HTTP transport and process host. It is designed to run either as a standalone daemon (Linux/Windows/macOS, Docker/systemd) or as a Tauri sidecar managed by `Magnetar-UI`.

## Goals / Non-Goals
- **Goals**:
  - Zero cold-start latency between consecutive requests by keeping loaded models resident in `magnetar-runtime`.
  - Drop-in compatibility with standard OpenAI clients (`openai` Python/TypeScript SDKs, `curl`, Open WebUI, `Magnetar-cli`, `Magnetar-UI`).
  - Clean separation between HTTP/JSON framing (`axum`), concurrency/cancellation (`tokio`), and inference (`magnetar-runtime`).
  - Graceful shutdown (`SIGINT`/`SIGTERM`) and prompt cancellation when an HTTP client drops a streaming connection.
- **Non-Goals**:
  - Custom binary RPC protocol (HTTP/JSON + SSE is sufficient and universally supported).
  - User account management or multi-tenant billing.

## Decisions
1. **HTTP stack: `axum` + `tokio` + `tower-http`**:
   - Native async streaming (`axum::response::Sse`), typed JSON extraction, clean middleware for CORS, request IDs, timeouts, and optional `Authorization: Bearer <key>` validation.
2. **Runtime bridge on dedicated blocking/inference worker(s)**:
   - `magnetar-runtime` inference is CPU/GPU-bound. Each generation request runs on a dedicated worker thread / `tokio::task::spawn_blocking` channel streaming tokens back to the async SSE task over a bounded `tokio::sync::mpsc` channel.
   - Dropping the SSE stream (client disconnect) triggers `magnetar-runtime` cancellation immediately.
3. **Resident model registry (`ModelManager`)**:
   - Tracks loaded `ModelRef` instances, active in-flight request counts, last-used timestamps, and optional idle-unload TTL (`--idle-timeout`).
   - Serializes load/unload transitions per model ID so concurrent requests for the same model share a single load.
4. **Configuration**:
   - CLI flags (`clap`) + environment variables (`MAGNETAR_HOST`, `MAGNETAR_PORT`, `MAGNETAR_API_KEY`, `MAGNETAR_MODEL_DIR`, `MAGNETAR_DEFAULT_MODEL`, `MAGNETAR_CORS_ORIGINS`).
   - Default bind address: `127.0.0.1:11434` (loopback-only by default for local security).
5. **OpenAI error envelope**:
   - All `/v1/*` errors return `{ "error": { "message": "...", "type": "...", "code": "..." } }` with accurate HTTP status codes (`400`, `401`, `404`, `429`, `500`, `503`), redacting sensitive internals via `magnetar-runtime` diagnostics.

## Risks / Trade-offs
- **Dependency resolution**: Until `magnetar-runtime` is published to crates.io, `Cargo.toml` pins git revisions of `Magnetar`, `Magnetar-loader-*`, and `Magnetar-provider-*` with `[patch]` overrides (matching `Magnetar-cli`).
- **GPU provider feature flags**: Native GPU providers (`cuda`, `metal`, `rocm`, `wgpu`) are behind optional Cargo features so CPU-only builds work everywhere without GPU SDKs.
