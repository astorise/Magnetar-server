## ADDED Requirements

### Requirement: Answers That Share A Computation
`Magnetar-server` SHALL advance the answers of a checkpoint in one computation where the Runtime allows it, and SHALL report for each loaded checkpoint how many answers one computation advances, with the reason when it is one. Sharing a computation SHALL NOT change what a request is answered beyond what the Provider documents for its rounding.

#### Scenario: Several requests on a model that shares computations
- **WHEN** the operator allows three requests at once and the Runtime can share the computation of the checkpoint
- **THEN** `GET /api/models/status` reports three answers per computation for it

#### Scenario: One request at a time
- **WHEN** the operator allows one request at once
- **THEN** the status reports one answer per computation and says that the server answers one request at a time
