## ADDED Requirements

### Requirement: Kernels are tuned only while a checkpoint is idle
`Magnetar-server` SHALL compare kernels only when the operator asks for it, only for the checkpoint and the kernels that the operator names, and only while that checkpoint has no request. It SHALL leave to the Runtime whether a kernel is accepted and whether it serves.

#### Scenario: Nothing was asked for
- **WHEN** the server is started without a tuning file
- **THEN** it compares no kernel, and checkpoints run the built-in ones

#### Scenario: A request arrives
- **WHEN** a request arrives for a checkpoint whose kernels are being compared
- **THEN** it is answered before the next step of the comparison, and the comparison resumes only after the idle delay

#### Scenario: The tuning cannot be used
- **WHEN** the tuning file or a file it names cannot be read, the checkpoint it names is not in the model directory, or the device takes no delivered kernel
- **THEN** the server exits with an error that says why, without listening

#### Scenario: The Runtime refuses a kernel
- **WHEN** the Runtime refuses every kernel that the operator named, or a comparison fails
- **THEN** the checkpoint keeps answering with the kernels that serve it, and the reason is logged

#### Scenario: The tuning ends
- **WHEN** every kernel was compared or the budget is spent
- **THEN** no more comparison runs until the checkpoint is loaded again, and the kernel that serves is logged
