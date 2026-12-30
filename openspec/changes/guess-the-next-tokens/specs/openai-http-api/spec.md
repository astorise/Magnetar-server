## ADDED Requirements

### Requirement: Guessed Tokens
`Magnetar-server` SHALL guess the tokens of an answer only when the operator asks for it, at most as many at a time as the operator allows. Guessing SHALL NOT change the text, the finish reason or the token counts of an answer. The `usage` of an answer that was guessed SHALL report the tokens guessed right and wrong, and `completion_tokens` SHALL NOT include the wrong ones. A request that the Runtime cannot guess SHALL be answered without guesses.

#### Scenario: The operator allows guesses
- **WHEN** the operator allows seven guesses and a request asks for a text that repeats itself
- **THEN** the answer is the one the server gives without guesses
- **AND** `usage.completion_tokens_details` counts at least one `accepted_prediction_tokens`

#### Scenario: Nothing is asked
- **WHEN** the operator names no number
- **THEN** no token is guessed and `usage` has no `completion_tokens_details`

#### Scenario: A constrained request
- **WHEN** the operator allows guesses and a request has an output constraint
- **THEN** it is answered under its constraint, without guesses
