## ADDED Requirements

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
