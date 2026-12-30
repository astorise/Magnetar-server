## ADDED Requirements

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
