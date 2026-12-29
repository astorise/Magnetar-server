# Design: Serve real checkpoints from memory

## Decisions

### D1. Each model has its own thread
The Runtime's `ProductionLoadedModel` cannot move to another thread, and it runs
one generation at a time. Each resident model therefore has one thread, which
loads it, answers the queued requests in order and unloads it. A request is a
message to that thread; its answer is a channel. Dropping the channel stops the
generation at the next token.

The channel has no size limit, so that a client that stops reading does not hold
the model for the others. It keeps at most the text of one generation.

### D2. A request holds its model until its generation ends
The admission permit, the count of active requests and the model's own count
travel with the generation, not with the HTTP connection. A client that leaves
releases nothing while the Runtime still works for it, and unloading a model in
use answers `409`.

### D3. Loading ends with one generated token
The Runtime checks the files of a checkpoint and the shapes it knows at load.
A configuration that its Model Component builds no graph for fails only at the
first generation. The server generates one token before it reports a checkpoint
as loaded, and refuses it with a `400` when that fails.

### D4. The operator's directory is the trust decision
A checkpoint is trusted because the operator put it in `--model-dir`: its digest
is computed when it is loaded and added to the Runtime's trust store, whose
checks still run. A model reference holds no separator, so a request names only
a direct subdirectory. This is a weaker statement than a signature, and enough
for files the operator already controls.

### D5. End tokens come from the checkpoint
The Runtime stops at the end tokens of the request. The server gives it those of
`generation_config.json`, `config.json` and the tokenizer together: a chat model
often has one for the end of a turn and one for the end of a text.

### D6. Stop sequences are matched on the text
The Runtime matches the tokens that its tokenizer produces for a stop sequence,
and leaves the sequence in the text. A model can write the same text with other
tokens, and an OpenAI answer excludes the sequence. The server matches the text
and holds back what may be the start of a sequence until the next token decides.

### D7. Sampling without a seed is random
Without a seed, the Runtime derives one from the scores, which gives the same
request the same answer each time. The server draws one instead.

### D8. Memory returns to the system at unload
glibc keeps the memory a thread freed. The server asks for its release after an
unload.

### D9. A checkpoint runs on the optimized CPU Provider
The reference CPU Provider is the correctness baseline and takes seconds per
token (see "Measured"). The optimized one comes from the same crate, runs on
every platform the server builds for, and uses vector instructions where the
processor has them. It keeps weights quantized in the checkpoint packed, and
multiplies those with int8 activations by default, which
`MAGNETAR_CPU_INT8_ACTIVATIONS=0` turns off. `qwen-test` stays on the reference
Provider: the Runtime opens it itself.

## Measured
`Qwen2.5-0.5B-Instruct` (revision `7ae5576`, 988 MB of bf16), release build, four
cloud cores, one run each, 2026-12-29. These figures describe one machine; they
are no benchmark.

| | Reference CPU | Optimized CPU |
| :--- | :--- | :--- |
| Load, with the generated token | 13.5 s | 7.3 s |
| Memory, loaded and used | 4.9 GB | 1.5 GB |
| Memory after unload, without and with D8 | 2.8 GB, 31 MB | 882 MB, 33 MB |
| Chat prompt of 41 tokens, one-word answer | 14.2 s and 15.7 s | 0.28 s and 0.37 s |
| Each further token | 2.4 s to 2.7 s | 30 ms |
| Model free after a client leaves | 2.9 s | 0.06 s |

Both answered "Paris" to the capital of France, twice, without another load, and
stopped by themselves. The optimized Provider's threads sleep between requests:
0.09 s of CPU in 8 s with the model loaded.

## Limits
- A character that spans several tokens is received as `�`: the Runtime's
  text deltas do not hold back an incomplete character. The fix belongs to
  Magnetar (task 4.1).
- The Runtime does not refuse a prompt longer than the model's context.
- The Android release build with the new dependencies was not run.
