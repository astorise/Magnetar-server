# openai-http-api Specification

## Purpose
TBD - created by archiving change implement-openai-http-server. Update Purpose after archive.
## Requirements
### Requirement: OpenAI Chat Completions Endpoint
`Magnetar-server` SHALL expose `POST /v1/chat/completions` accepting OpenAI-compatible chat request payloads (`model`, `messages`, `temperature`, `top_p`, `max_tokens`, `stop`, `stream`) and delegating inference to `magnetar-runtime`.

#### Scenario: Non-streaming chat completion succeeds
- **WHEN** a client sends `POST /v1/chat/completions` with `stream: false` (or omitted) for a loaded model
- **THEN** the server SHALL execute generation through `magnetar-runtime` and return HTTP `200` with an OpenAI `chat.completion` JSON object containing `id`, `object`, `created`, `model`, `choices`, and `usage`

#### Scenario: Streaming chat completion via SSE
- **WHEN** a client sends `POST /v1/chat/completions` with `stream: true`
- **THEN** the server SHALL return `Content-Type: text/event-stream` emitting `data: <chat.completion.chunk JSON>\n\n` events as tokens are produced, terminated by `data: [DONE]\n\n`

#### Scenario: Client disconnect cancels generation
- **WHEN** a streaming client closes the HTTP connection mid-generation
- **THEN** the server SHALL propagate cancellation to `magnetar-runtime` and release inference resources promptly

### Requirement: OpenAI Completions, Embeddings, and Models Endpoints
`Magnetar-server` SHALL expose `POST /v1/completions`, `POST /v1/embeddings`, `GET /v1/models`, and `GET /v1/models/{id}` using OpenAI-compatible JSON schemas.

#### Scenario: Listing loaded and available models
- **WHEN** a client requests `GET /v1/models`
- **THEN** the server SHALL return HTTP `200` with `{"object": "list", "data": [...]}` listing available models

#### Scenario: Unknown model returns structured OpenAI error
- **WHEN** a client requests inference for an unknown or unloaded model that cannot be resolved
- **THEN** the server SHALL return HTTP `404` with an OpenAI error JSON envelope (`error.message`, `error.type`, `error.code`)

### Requirement: Authentication and Security Defaults
`Magnetar-server` SHALL bind to `127.0.0.1` by default and SHALL enforce `Authorization: Bearer <token>` on `/v1/*` and `/api/*` whenever `MAGNETAR_API_KEY` (or `--api-key`) is configured.

#### Scenario: Missing or invalid bearer token is rejected
- **WHEN** `MAGNETAR_API_KEY` is configured and a client calls `/v1/chat/completions` without a matching bearer token
- **THEN** the server SHALL return HTTP `401` without invoking `magnetar-runtime`

