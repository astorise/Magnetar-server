# Magnetar Server (`magnetar-server`)

Standalone OpenAI-compatible HTTP inference server built on top of [Magnetar](https://github.com/astorise/Magnetar) (`magnetar-runtime`).

## Planned Capabilities
- OpenAI-compatible HTTP/SSE endpoints (`/v1/chat/completions`, `/v1/completions`, `/v1/embeddings`, `/v1/models`)
- Resident model lifecycle management (`/api/models/load`, `/api/models/unload`, `/api/models/status`, `/api/system`, `/health`)
- Runs standalone (CLI/systemd/Docker) or as a Tauri sidecar for [Magnetar-UI](https://github.com/astorise/Magnetar-UI)

See `openspec/changes/implement-openai-http-server/` for the full implementation specification and task breakdown.
