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

### Requirement: Generation Options of a Checkpoint
For a checkpoint, `POST /v1/chat/completions` and `POST /v1/completions` SHALL follow `max_tokens`, `temperature`, `top_p`, `seed` and `stop`, SHALL report the token counts of the model's tokenizer, and SHALL report `finish_reason` `length` when the token limit ended the text and `stop` otherwise. An invalid value SHALL return `400`, before the first event of a stream.

#### Scenario: Greedy by default
- **WHEN** two requests without `temperature` send the same messages
- **THEN** both answers SHALL be the same text

#### Scenario: A seed repeats a sampled answer
- **WHEN** two requests send the same messages, a `temperature` above zero and the same `seed`
- **THEN** both answers SHALL be the same text

#### Scenario: A stop sequence ends the text
- **WHEN** the model writes one of the `stop` sequences, in whichever tokens
- **THEN** the text SHALL end before that sequence with `finish_reason` `stop`
- **AND** a stream SHALL NOT send any part of the sequence

#### Scenario: The model ends its answer
- **WHEN** the model generates one of the end tokens its checkpoint declares
- **THEN** the text SHALL end there with `finish_reason` `stop`

### Requirement: Generation Stops With Its Client
For a checkpoint, `Magnetar-server` SHALL stop a generation, streaming or not, at the token after its client closes the connection. A client that stops reading without closing SHALL NOT hold the model for other requests.

#### Scenario: Client leaves during a long generation
- **WHEN** a client closes its connection while its generation runs
- **THEN** the generation SHALL stop and the model SHALL answer the next request

#### Scenario: Client stops reading
- **WHEN** a streaming client keeps its connection open without reading it
- **THEN** another request on the same model SHALL be answered

### Requirement: Requests a Checkpoint Cannot Answer
`Magnetar-server` SHALL return `400` to chat messages for a checkpoint without a chat template, and to `POST /v1/embeddings` for any checkpoint.

#### Scenario: No chat template
- **WHEN** a client sends chat messages to a checkpoint without a chat template
- **THEN** the server SHALL return `400`
- **AND** `POST /v1/completions` SHALL still answer for that model

#### Scenario: No invented embeddings
- **WHEN** a client requests embeddings from a checkpoint
- **THEN** the server SHALL return `400` rather than a vector the model did not compute
