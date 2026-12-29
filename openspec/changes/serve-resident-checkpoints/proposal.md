# Proposal: Serve real checkpoints from memory

## Why
The server only answers with `qwen-test`, a test model that emits a few letters.
`--model-dir` is accepted and ignored, and each request opens a new Runtime
session that loads the test model again. The requirement "Consecutive requests
reuse resident model" has therefore never held for real weights, and nothing
that needs a model kept in memory, such as tuning its kernels while the server
is idle, can be connected.

## What Changes
- `--model-dir` serves the Hugging Face checkpoints it holds, one per
  subdirectory, on the reference CPU Provider.
- A checkpoint is loaded once, by the first request that names it or by
  `/api/models/load`, and stays in memory until it is unloaded.
- `/v1/chat/completions` and `/v1/completions` follow `max_tokens`,
  `temperature`, `top_p`, `seed` and `stop` for a checkpoint, stream its tokens
  as they are produced, and report the Runtime's token counts and the reason the
  text ended.
- A model that fails to load is no longer listed as loaded.
- `qwen-test` keeps its behavior.

## Not in this change
- Another Provider than the reference CPU one, and GGUF checkpoints.
- Batching: a model runs one generation at a time.
- The speed of the reference CPU Provider (see design.md, "Measured").

## Impact
- Code: `src/resident_model.rs` (new), `src/model_manager.rs`, `src/openai.rs`,
  `src/admin.rs`, `src/error.rs`.
- Dependencies: `magnetar-loader-huggingface`, `magnetar-provider-cpu` and
  `magnetar-format-safetensors`, pinned to the commits Magnetar pins. `libc` on
  Linux.
