# server-model-lifecycle Delta

## ADDED Requirements

### Requirement: Inference Admission Bound
`Magnetar-server` SHALL admit at most `--max-concurrent-requests` (env `MAGNETAR_MAX_CONCURRENT_REQUESTS`) concurrent inference requests when configured, and SHALL reject excess requests with HTTP `429` and an OpenAI error envelope (`error.type` `rate_limit_error`, `error.code` `admission_limit_exceeded`) without invoking `magnetar-runtime`. When unset, admission is unbounded.

#### Scenario: Admission limit reached
- **WHEN** the configured number of inference requests is in flight and another inference request arrives
- **THEN** the server SHALL return HTTP `429` with the OpenAI error envelope and SHALL NOT start a runtime session for the rejected request

#### Scenario: Permit released after disconnect
- **WHEN** an in-flight streaming request's client disconnects
- **THEN** the server SHALL cancel that request's runtime session, return its in-flight accounting to zero, and release its admission permit

### Requirement: Per-Session Runtime Attribution
`Magnetar-server` SHALL execute every inference request through its own `magnetar-runtime` session and SHALL attribute each stream and each cancellation to that session. The id that a client gets SHALL be the Runtime's own, or one that `GET /api/system` resolves to it when the Runtime opens the session later, after the request has waited for its turn; for such a request the Runtime's id is listed in `recent_generations` once its generation has ended. `recent_generations` lists the last 32 generations that the Runtime answered, cancelled ones included. A generation that fails, and a request whose client left before the Runtime opened its session, has no entry; a stream of the latter is still listed in `cancelled_session_ids`.

#### Scenario: Stream carries its session id
- **WHEN** a client opens a streaming completion
- **THEN** the response SHALL carry a session id in the `x-magnetar-session-id` header and lifecycle log lines SHALL name the same id

#### Scenario: Concurrent requests to a checkpoint
- **WHEN** several clients ask the same checkpoint at once, and one of them leaves before its answer ends
- **THEN** each other client SHALL receive the text that the Runtime's API generates for its request alone
- **AND** `recent_generations` in `GET /api/system` SHALL name, for each session id, a different Runtime session, and SHALL mark as cancelled only that of the client that left

#### Scenario: Disconnect cancellation is attributed
- **WHEN** a streaming client disconnects mid-stream
- **THEN** the server SHALL cancel that stream's runtime session and record the session id in `GET /api/system` (`cancelled_requests`, `cancelled_session_ids`) and in `GET /metrics` (`magnetar_server_cancelled_requests_total`)

## MODIFIED Requirements

### Requirement: Health, Metrics, and System Discovery
`Magnetar-server` SHALL expose `GET /health` for liveness/readiness probes and `GET /api/system` reporting discovered Providers, Devices, server version, request accounting, cancelled sessions, and the Runtime sessions of the last generations on checkpoints for clients such as `Magnetar-UI`.

#### Scenario: Health probe responds without model loaded
- **WHEN** a client sends `GET /health` to a running server with zero models loaded
- **THEN** the server SHALL return HTTP `200` with `{"status": "ok"}`

#### Scenario: System info reports cancellation accounting
- **WHEN** a client sends `GET /api/system` after streaming clients disconnected
- **THEN** the response SHALL include `cancelled_requests` and the cancelled session ids in `cancelled_session_ids`
