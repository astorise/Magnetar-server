# Proposal: Advance several answers in one computation

## Why
Several requests of a checkpoint advance together, but each step computes one
request after the other: the clients together get no more tokens than one alone.
The Runtime can now run the decode step of several sessions in one pass (Magnetar
change `decode-sessions-in-one-pass`), where the Provider has the operators for
it. The CPU and CUDA Providers now do.

## What Changes
- The pinned Runtime and Providers share passes between the sessions the server
  already serves together. No request, option or answer changes.
- `GET /api/models/status` has `decode_passes` for a loaded checkpoint: how many
  answers one pass advances, and why when it is one. The log says it at load.

## Limits
- Prompts are still read one after the other.
- A model with recurrent state, a compact history, or layers over several
  devices advances its answers one by one, and the status says so.
- On the CPU Provider, a dense product of several rows and one of a single row
  round differently in the last bits. The greedy tokens were the same in every
  measurement, but two scores that close could swap.

## Impact
- Code: `src/resident_model.rs`, `src/model_manager.rs`.
- Dependencies: `magnetar-runtime`, `magnetar-provider-cpu` and
  `magnetar-provider-cuda` at the commits that share passes.
