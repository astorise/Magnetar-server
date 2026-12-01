## 1. Project Bootstrap & Runtime Wiring
- [x] 1.1 Initialize `Cargo.toml` (`edition = "2024"`, `axum`, `tokio`, `tower-http`, `serde`, `serde_json`, `clap`, `tracing`, `tracing-subscriber`) and wire git dependencies for `magnetar-runtime`, `magnetar-loader-huggingface`, `magnetar-loader-gguf`, and `magnetar-provider-cpu` (with optional features for GPU providers)
- [x] 1.2 Add CLI/env configuration parsing (`--host`, `--port`, `--api-key`, `--model-dir`, `--default-model`, `--cors-origin`, `--idle-timeout`) with loopback-only default (`127.0.0.1:11434`)
- [x] 1.3 Implement structured error types mapping `magnetar-runtime` errors to OpenAI JSON error envelopes and HTTP status codes

## 2. Resident Model Manager & Runtime Bridge
- [x] 2.1 Implement `ModelManager` to load, cache, track in-flight requests, and unload resident models via `magnetar-runtime`
- [x] 2.2 Implement async-to-runtime inference bridge using bounded `tokio::sync::mpsc` token channels with client-disconnect cancellation
- [x] 2.3 Implement `POST /api/models/load`, `POST /api/models/unload`, `GET /api/models/status`, `GET /api/system`, and `GET /health`

## 3. OpenAI-Compatible Endpoints
- [x] 3.1 Implement `GET /v1/models` and `GET /v1/models/{id}`
- [x] 3.2 Implement `POST /v1/chat/completions` (non-streaming JSON and SSE `stream: true` with `[DONE]` terminator)
- [x] 3.3 Implement `POST /v1/completions` (non-streaming and SSE streaming)
- [x] 3.4 Implement `POST /v1/embeddings`
- [x] 3.5 Add optional `Authorization: Bearer` authentication middleware and CORS configuration

## 4. Testing, Packaging & CI
- [x] 4.1 Add HTTP integration tests covering `/health`, `/v1/models`, `/v1/chat/completions` (streaming & non-streaming), error envelopes, auth rejection, and cancellation on disconnect
- [x] 4.2 Add multi-OS GitHub Actions CI (`rustfmt`, `clippy -D warnings`, `cargo test --locked` on `ubuntu-latest`, `windows-latest`, `macos-latest`)
- [x] 4.3 Add `Dockerfile` and release binary packaging (including sidecar naming for `Magnetar-UI`)
- [x] 4.4 Document API endpoints, environment variables, and `curl` / OpenAI SDK examples in `README.md`
