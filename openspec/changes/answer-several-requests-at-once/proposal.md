# Proposal: Answer several requests at once

## Why
A checkpoint finishes one answer before it starts the next, so a client that
arrives during a long answer waits for its end. The Runtime can now advance
several sessions together and take in new ones while they run (Magnetar change
`serve-continuous-batches-with-qos`, tasks 1.1 and 1.3).

## What Changes
- `--max-active-sessions <N>` (`MAGNETAR_MAX_ACTIVE_SESSIONS`), 1 by default,
  says how many requests of one checkpoint advance together.
- Every request of a checkpoint goes through the Runtime's serving, with one
  session at a time by default. There is no second path to keep in step.
- A request that streams is of the interactive class, any other of the batch
  class (Magnetar's owner decision I4). The class decides which one goes first,
  never what it is answered.
- A long prompt is read in parts of 256 tokens when several requests may run
  and the model allows it.

## Limits
- The sessions of one step run one after the other: a client waits less for its
  first token, but the model gives no more tokens per second.
- Every active request holds its own history memory. The Runtime refuses what
  does not fit, and the request then waits for another to end.
- A failure that stops the Runtime's serving ends every request of that model.
- Not measured on a GPU, where recorded steps belong to one session's memory.
- It stays off by default until it is.

## Not in this change
- One computation for several sessions, and the throughput it would give.
- A limit in bytes, per-client quotas, or a class chosen by the client.
- The built-in fixture model, which keeps answering each request on its own.

## Impact
- Code: `src/resident_model/answers.rs` (new), `src/resident_model.rs`,
  `src/model_manager.rs`, `src/config.rs`.
- Dependencies: `magnetar-runtime` at the commit that serves sessions as they
  arrive.
