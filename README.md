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
