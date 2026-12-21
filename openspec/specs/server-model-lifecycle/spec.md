# server-model-lifecycle Specification

## Purpose
TBD - created by archiving change implement-openai-http-server. Update Purpose after archive.
## Requirements
### Requirement: Resident Model Lifecycle Management
`Magnetar-server` SHALL maintain loaded models resident in memory across HTTP requests and SHALL expose `POST /api/models/load`, `POST /api/models/unload`, and `GET /api/models/status`.

#### Scenario: Consecutive requests reuse resident model
- **WHEN** two consecutive `POST /v1/chat/completions` requests target the same loaded model
- **THEN** the server SHALL reuse the resident model instance in `magnetar-runtime` without reloading weights from disk

#### Scenario: Explicit unload frees model resources
- **WHEN** an operator sends `POST /api/models/unload` for a loaded model with no active requests
- **THEN** the server SHALL unload the model via `magnetar-runtime` and report it as unloaded in `GET /api/models/status`

### Requirement: Health, Metrics, and System Discovery
`Magnetar-server` SHALL expose `GET /health` for liveness/readiness probes and `GET /api/system` reporting discovered Providers, Devices, and server version for clients such as `Magnetar-UI`.

#### Scenario: Health probe responds without model loaded
- **WHEN** a client sends `GET /health` to a running server with zero models loaded
- **THEN** the server SHALL return HTTP `200` with `{"status": "ok"}`

### Requirement: Runtime Boundary Preservation
`Magnetar-server` SHALL NOT bypass `magnetar-runtime` artifact validation, trust verification, or Capability/Provider resolution.

#### Scenario: Untrusted artifact is rejected
- **WHEN** `POST /api/models/load` references an artifact rejected by `magnetar-runtime` validation
- **THEN** the server SHALL return a structured `4xx` error and SHALL NOT bypass trust checks

