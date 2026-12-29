# Magnetar Server (`magnetar-server`)

Standalone OpenAI-compatible HTTP inference server built on top of [Magnetar](https://github.com/astorise/Magnetar) (`magnetar-runtime`).

## Quick Start

```bash
cargo run --release
# Listening on http://127.0.0.1:11434
```

### Configuration (CLI flags / env vars)
| Flag | Env var | Default | Description |
| :--- | :--- | :--- | :--- |
| `--host` | `MAGNETAR_HOST` | `127.0.0.1` | Bind address |
| `--port` | `MAGNETAR_PORT` | `11434` | Listen port |
| `--api-key` | `MAGNETAR_API_KEY` | *(none)* | Optional Bearer token for `/v1/*` and `/api/*` |
| `--default-model` | `MAGNETAR_DEFAULT_MODEL` | *(none)* | Pre-load a model at startup (e.g. `qwen-test`) |
| `--cors-origins` | `MAGNETAR_CORS_ORIGINS` | `*` | Comma-separated allowed CORS origins |
| `--max-concurrent-requests` | `MAGNETAR_MAX_CONCURRENT_REQUESTS` | *(unbounded)* | Max concurrent inference requests before `429` (`rate_limit_error` / `admission_limit_exceeded`) |

### Example Requests

```bash
# Health check
curl http://127.0.0.1:11434/health

# OpenAI-compatible chat completion
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"stream":false}'

# OpenAI-compatible SSE streaming
curl -N http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"stream":true}'
```

### Sessions, Cancellation & Admission

- Every inference request executes through its own `magnetar-runtime` session. Streaming responses carry that session id in the `x-magnetar-session-id` header, and lifecycle events are logged with it.
- Dropping a streaming connection mid-generation cancels that runtime session. Cancellations are counted in `GET /api/system` (`cancelled_requests`, `cancelled_session_ids`) and exposed as `magnetar_server_cancelled_requests_total` in `GET /metrics`.
- With `--max-concurrent-requests N`, inference requests beyond `N` in flight are rejected with HTTP `429` and an OpenAI error envelope.

### Output constraints

`POST /v1/chat/completions` accepts an OpenAI `response_format` (`{"type":"text"}` or `{"type":"json_schema","json_schema":{"schema":{...}}}`) and a `regex` extension. Both map to the `magnetar-runtime` precompiled output constraint: every generated token must keep the output on the grammar. Without either field the output is unchanged.

```bash
# Regex: the whole completion must match [a-z]{4}
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"regex":"[a-z]{4}"}'

# JSON Schema (enum over literal values)
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"response_format":{"type":"json_schema","json_schema":{"schema":{"enum":[1,2]}}}}'
```

- Regex supports literals, `[...]` classes with ranges and `\d \w \s`, alternation, groups, `?`, `*`, `+` and `{m,n}`. JSON Schema supports `object`, `string`, `integer`, `number`, `boolean`, `null`, `array` (single `items`), and `enum`/`const`. Anything else (for example `.` or a schema `pattern`) returns `400` with code `unsupported_output_constraint`; a malformed grammar returns `400` with `invalid_output_constraint`. A constrained request never falls back to unconstrained output.
- `response_format` types other than `text` and `json_schema`, and setting both `response_format` and `regex`, return `400`.
- Limitation: the Qwen fixture generates at most 4 new tokens per turn, and the server does not check that the output reached an accepting state. A grammar that cannot complete within that budget returns the prefix produced, with `finish_reason: "stop"`.

## Updating Magnetar

`fixtures/qwen-real.component.wasm` is a copy of `magnetar-runtime/fixtures/components/qwen-real.component.wasm` at the pinned `magnetar-runtime` commit. A pin update takes the `.wasm` file and its `.magnetar-component.yaml` from the same commit: the Runtime accepts that one Component, by digest. With another one, loading `qwen-test` still answers `200`, but every generation fails with `DigestMismatch`.

## Release Artifacts & Docker

Tagging a release (`git tag v0.1.0 && git push origin v0.1.0`) builds and publishes:

- **Prebuilt binaries** (named for both direct use and Tauri `externalBin` sidecar bundling, plus `.tar.gz`/`.zip` archives and `SHA256SUMS.txt`):
  - Linux x64 (`x86_64-unknown-linux-gnu`)
  - Linux ARM64 (`aarch64-unknown-linux-gnu`)
  - macOS Apple Silicon (`aarch64-apple-darwin`)
  - macOS Intel (`x86_64-apple-darwin`)
  - Windows x64 (`x86_64-pc-windows-msvc`)
  - Android ARM64 (`aarch64-linux-android`)
- **Multi-arch Docker image** (`linux/amd64`, `linux/arm64`) on GHCR:
  ```bash
  docker run -p 11434:11434 ghcr.io/astorise/magnetar-server:latest
  ```
