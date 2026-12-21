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
`Magnetar-server` SHALL execute every inference request through its own `magnetar-runtime` session and SHALL attribute each stream and each cancellation to that session id.

#### Scenario: Stream carries its runtime session id
- **WHEN** a client opens a streaming completion
- **THEN** the response SHALL carry the runtime session id in the `x-magnetar-session-id` header and lifecycle log lines SHALL name the same id

#### Scenario: Disconnect cancellation is attributed
- **WHEN** a streaming client disconnects mid-stream
- **THEN** the server SHALL cancel that stream's runtime session and record the session id in `GET /api/system` (`cancelled_requests`, `cancelled_session_ids`) and in `GET /metrics` (`magnetar_server_cancelled_requests_total`)

## MODIFIED Requirements

### Requirement: Health, Metrics, and System Discovery
`Magnetar-server` SHALL expose `GET /health` for liveness/readiness probes and `GET /api/system` reporting discovered Providers, Devices, server version, request accounting, and cancelled runtime sessions for clients such as `Magnetar-UI`.

#### Scenario: Health probe responds without model loaded
- **WHEN** a client sends `GET /health` to a running server with zero models loaded
- **THEN** the server SHALL return HTTP `200` with `{"status": "ok"}`

#### Scenario: System info reports cancellation accounting
- **WHEN** a client sends `GET /api/system` after streaming clients disconnected
- **THEN** the response SHALL include `cancelled_requests` and the cancelled runtime session ids in `cancelled_session_ids`
