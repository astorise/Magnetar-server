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
