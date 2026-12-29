# Proposal: Tune kernels while a checkpoint is idle

## Why
The Runtime can deliver a signed kernel to a loaded model, compare it with the
one that serves, and let it serve if it is faster. A host has to give it the idle
time and the kernels, and none does (Magnetar change
`run-bounded-external-autotuning`, task 2.1). The server now keeps a checkpoint
in memory on one thread and can run it on a GPU, which was missing until then.

## What Changes
- `--kernel-tuning <FILE>` (`MAGNETAR_KERNEL_TUNING`), off by default, names a
  model, precompiled kernels for one operator, whom to trust, the prompts to
  compare them with, and a budget.
- When that model has had no request for a while, its thread runs the Runtime's
  comparison one step at a time. A request comes before the next step.
- The Runtime keeps every decision: trust, permission, qualification, gain,
  regressions. The server adds no rule of its own.
- A file that cannot be used stops the server at startup. A kernel that the
  Runtime refuses does not: the model serves with the built-in ones.

## Limits
- A request that arrives during a step waits until it ends: up to three
  generations of the prompts.
- Nothing watches a kernel once it serves, so nothing takes it back before the
  model is unloaded. A gain too small to be automatic is only logged.
- The choice is not kept from one load to the next.
- Only the CUDA Provider prepares delivered kernels.
- No kernel faster than the built-in ones exists yet. Until one does, a tuning
  ends without changing anything.

## Not in this change
- Looking for kernels, or fetching them from a registry.
- Tuning several models or operators, or the built-in fixture model.
- Reporting a tuning over HTTP.

## Impact
- Code: `src/kernel_tuning.rs` (new), `src/resident_model.rs`,
  `src/model_manager.rs`, `src/config.rs`, `src/main.rs`.
- Dependencies: `magnetar-runtime` at the commit that reads signatures and
  evidence from files. Two crates of Magnetar's own tests, for this server's
  tests only.
