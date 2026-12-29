## ADDED Requirements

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
