# openai-http-api Delta

## MODIFIED Requirements

### Requirement: OpenAI Chat Completions Endpoint
`Magnetar-server` SHALL expose `POST /v1/chat/completions` accepting OpenAI-compatible chat request payloads (`model`, `messages`, `temperature`, `top_p`, `max_tokens`, `stop`, `stream`) and delegating inference to `magnetar-runtime` through a dedicated runtime session per request.

#### Scenario: Non-streaming chat completion succeeds
- **WHEN** a client sends `POST /v1/chat/completions` with `stream: false` (or omitted) for a loaded model
- **THEN** the server SHALL execute generation through `magnetar-runtime` and return HTTP `200` with an OpenAI `chat.completion` JSON object containing `id`, `object`, `created`, `model`, `choices`, and `usage`

#### Scenario: Streaming chat completion via SSE
- **WHEN** a client sends `POST /v1/chat/completions` with `stream: true`
- **THEN** the server SHALL return `Content-Type: text/event-stream` emitting `data: <chat.completion.chunk JSON>\n\n` events as tokens are produced, terminated by `data: [DONE]\n\n`, and SHALL carry the request's runtime session id in the `x-magnetar-session-id` response header

#### Scenario: Client disconnect cancels generation
- **WHEN** a streaming client closes the HTTP connection mid-generation
- **THEN** the server SHALL propagate cancellation to the very `magnetar-runtime` session the stream executed through and release inference resources promptly
