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

### Requirement: Checkpoints of the Model Directory
`Magnetar-server` SHALL serve the Hugging Face checkpoints that are direct subdirectories of the directory given by `--model-dir`, under the name of the subdirectory. It SHALL load a checkpoint when a request first names it or when `POST /api/models/load` does, at most once for concurrent requests, and SHALL keep it in memory until it is unloaded.

#### Scenario: A loaded checkpoint does not need its files
- **WHEN** a checkpoint is loaded and its files are then removed
- **THEN** the server SHALL still answer requests for that model

#### Scenario: Concurrent first requests load once
- **WHEN** several requests name a checkpoint that is not loaded
- **THEN** the server SHALL load it once and answer all of them

#### Scenario: Available checkpoints are listed
- **WHEN** a client requests `GET /api/models/status` and the model directory holds a checkpoint that is not loaded
- **THEN** the server SHALL list it as not loaded

### Requirement: A Loaded Model Can Answer
`Magnetar-server` SHALL report a checkpoint as loaded only after the model has generated a token. It SHALL refuse with a structured `4xx` error a checkpoint that is malformed, incomplete, of an unsupported architecture, or that does not run, and SHALL NOT list it as loaded.

#### Scenario: Configuration and weights disagree
- **WHEN** a request names a checkpoint whose `config.json` announces other shapes than its weights have
- **THEN** the server SHALL return a `4xx` error
- **AND** SHALL report the model as not loaded

### Requirement: A Model in Use Is Not Unloaded
`Magnetar-server` SHALL answer `409` to `POST /api/models/unload` while a generation on that model runs or waits, including one whose client has left and that has not stopped yet.

#### Scenario: Unload during a generation
- **WHEN** an operator unloads a model that is generating
- **THEN** the server SHALL return `409` and the generation SHALL continue

### Requirement: The operator chooses the device of the checkpoints
`Magnetar-server` SHALL run the checkpoints of its model directory on the device that the operator names, and on the CPU when none is named. It SHALL NOT run them on another device than the one named.

#### Scenario: The device cannot be used at startup
- **WHEN** the server is started on a GPU that is absent or whose kernels cannot be compiled
- **THEN** it exits with an error that says why, without listening

#### Scenario: The device cannot be used when a checkpoint is loaded
- **WHEN** a checkpoint is loaded and the device named can no longer be used
- **THEN** the load is refused with `503` and the checkpoint is reported as not loaded

#### Scenario: The Provider is reported
- **WHEN** a client reads `/api/system` or the status of a checkpoint
- **THEN** it gets the Provider of the device named by the operator
