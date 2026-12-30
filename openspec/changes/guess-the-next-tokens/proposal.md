# Proposal: Guess the next tokens of an answer

## Why
The Runtime can guess the next tokens of an answer from the text before them and
check several in one pass (Magnetar change
`verify-speculative-and-mtp-generation`), also for the sessions a service runs
(`speculate-in-served-sessions`). An answer that copies its prompt comes twice as
fast on a CPU. No client of this server can use it: nothing asks for it.

## What Changes
- `--max-draft-tokens <N>` (`MAGNETAR_MAX_DRAFT_TOKENS`), 0 to 7, says how many
  tokens may be guessed at a time. 0 is the default and guesses none.
- `usage` has `completion_tokens_details` for an answer that was guessed, with
  OpenAI's names for predicted tokens.
- A request with an output constraint is answered without guesses, because the
  Runtime refuses the two together.

## Why the operator decides, and not the request
What it changes is speed, which depends on the machine and the model. An answer
is the same either way, so a client has nothing to choose.

## Limits
- Off by default: an answer whose guesses are mostly wrong gets slower.
- While several answers advance in one computation, none is guessed.
- A streamed answer has no `usage`, as before, so it does not say how many
  tokens were guessed.

## Impact
- Code: `src/config.rs`, `src/model_manager.rs`, `src/resident_model.rs`,
  `src/resident_model/answers.rs`, `src/openai.rs`.
- Dependencies: `magnetar-runtime` at the commit whose served sessions speculate.
