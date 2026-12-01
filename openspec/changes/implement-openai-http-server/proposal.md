# Proposal: Implement OpenAI-Compatible HTTP Server (`Magnetar-server`)

## Why
Magnetar's core runtime (`magnetar-runtime`) owns local inference execution, model residency, tokenization, and streaming, while `Magnetar-cli` and `Magnetar-UI` are client applications. Running inference one-shot inside a CLI process forces cold-loading multi-gigabyte model weights on every invocation and cannot serve external OpenAI-compatible clients (Open WebUI, IDE extensions, Python/JS SDKs, or `Magnetar-UI`).

`Magnetar-server` provides a dedicated, lightweight HTTP server daemon that keeps models resident in RAM/VRAM across requests and exposes both an OpenAI-compatible API (`/v1/*`) and operational/admin endpoints (`/api/*`, `/health`, `/metrics`).

## What Changes
- Initialize the standalone Rust binary crate `magnetar-server` (`edition = "2024"`, `axum` + `tokio`) depending on `magnetar-runtime`, `magnetar-loader-*`, and `magnetar-provider-*`.
- Implement OpenAI-compatible inference endpoints:
  - `POST /v1/chat/completions` (non-streaming JSON and SSE `stream: true`)
  - `POST /v1/completions` (non-streaming JSON and SSE `stream: true`)
  - `POST /v1/embeddings`
  - `GET /v1/models` and `GET /v1/models/{id}`
- Implement resident model lifecycle and server management endpoints:
  - `POST /api/models/load`, `POST /api/models/unload`, `GET /api/models/status`
  - `GET /api/system` (available Providers, Devices, memory/VRAM telemetry)
  - `GET /health` and `GET /metrics`
- Implement structured error mapping (`magnetar-runtime` errors -> OpenAI-compatible JSON error envelopes + HTTP status codes), client disconnect cancellation, bearer-token authentication (optional), and CORS configuration.
- Add multi-OS CI (`ubuntu-latest`, `windows-latest`, `macos-latest`) and Docker image packaging.

## Capabilities

### New Capabilities
- `openai-http-api`: OpenAI-compatible HTTP/SSE endpoints for chat completions, text completions, embeddings, and model listing backed by `magnetar-runtime`.
- `server-model-lifecycle`: Resident model registry, load/unload admin endpoints, request queueing, client-disconnect cancellation, and system/health telemetry.

### Modified Capabilities
- None (initial implementation of `Magnetar-server`).

## Non-Goals
- Implementing CLI UX, workspace file access, Git integration, tool execution, or agent loops (owned by `Magnetar-cli` and clients).
- Implementing multi-node cluster scheduling or distributed routing (owned by Tachyon).
- Bypassing `magnetar-runtime` artifact verification, trust store checks, or Capability/Provider resolution.
- Bundling a web UI inside `magnetar-server` (owned by `Magnetar-UI`).

## Impact
- Enables `Magnetar-cli` to become a thin HTTP client and `Magnetar-UI` (Tauri) to run `magnetar-server` as a local sidecar or connect to a remote GPU host.
- Enables immediate interoperability with standard OpenAI SDKs and third-party UIs.
