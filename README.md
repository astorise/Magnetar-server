# Magnetar Server (`magnetar-server`)

Standalone OpenAI-compatible HTTP inference server built on top of [Magnetar](https://github.com/astorise/Magnetar) (`magnetar-runtime`).

## Quick Start

```bash
cargo run --release
# Listening on http://127.0.0.1:11434
```

### Configuration (CLI flags / env vars)
| Flag | Env var | Default | Description |
| :--- | :--- | :--- | :--- |
| `--host` | `MAGNETAR_HOST` | `127.0.0.1` | Bind address |
| `--port` | `MAGNETAR_PORT` | `11434` | Listen port |
| `--api-key` | `MAGNETAR_API_KEY` | *(none)* | Optional Bearer token for `/v1/*` and `/api/*` |
| `--model-dir` | `MAGNETAR_MODEL_DIR` | *(none)* | Directory of checkpoints to serve, one per subdirectory (see [Serving a checkpoint](#serving-a-checkpoint)) |
| `--device` | `MAGNETAR_DEVICE` | `cpu` | Where checkpoints run: `cpu`, or `cuda` in a build that has it (see [Running on an NVIDIA GPU](#running-on-an-nvidia-gpu)) |
| `--kernel-tuning` | `MAGNETAR_KERNEL_TUNING` | *(none)* | File naming kernels to try on one checkpoint while it has no request (see [Trying kernels while idle](#trying-kernels-while-idle)) |
| `--default-model` | `MAGNETAR_DEFAULT_MODEL` | *(none)* | Pre-load a model at startup (e.g. `qwen-test`), before the server listens |
| `--cors-origins` | `MAGNETAR_CORS_ORIGINS` | `*` | Comma-separated allowed CORS origins |
| `--max-active-sessions` | `MAGNETAR_MAX_ACTIVE_SESSIONS` | `4` | Requests that one checkpoint answers at once; the others wait (see [Answering several requests at once](#answering-several-requests-at-once)) |
| `--max-draft-tokens` | `MAGNETAR_MAX_DRAFT_TOKENS` | `0` | Most tokens of an answer guessed at a time, up to 7; `0` guesses none (see [Guessing the next tokens](#guessing-the-next-tokens)) |
| `--max-concurrent-requests` | `MAGNETAR_MAX_CONCURRENT_REQUESTS` | *(unbounded)* | Max concurrent inference requests before `429` (`rate_limit_error` / `admission_limit_exceeded`) |

### Example Requests

```bash
# Health check
curl http://127.0.0.1:11434/health

# OpenAI-compatible chat completion
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"stream":false}'

# OpenAI-compatible SSE streaming
curl -N http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"stream":true}'
```

### Serving a checkpoint

`qwen-test` is a built-in test model: it answers any prompt with a few letters. To serve a real model, put its Hugging Face files (`config.json`, `tokenizer.json`, `tokenizer_config.json`, `*.safetensors`, and `generation_config.json` or `chat_template.jinja` when it has them) in a subdirectory of `--model-dir`. The name of the subdirectory is the model id.

```bash
cargo run --release -- --model-dir ~/models   # holds ~/models/qwen2.5-0.5b-instruct/

curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen2.5-0.5b-instruct","messages":[{"role":"user","content":"Hello!"}],"temperature":0.7}'
```

- The first request that names a checkpoint loads it, as `POST /api/models/load` does. It then stays in memory until `POST /api/models/unload`: later requests read nothing from disk.
- Loading ends with the generation of one token, so that a checkpoint reported as loaded can answer. One that is incomplete, malformed or of an unsupported architecture is refused with a `400`. The bundled Model Component runs the Qwen2, Qwen2-MoE, Qwen3.5 and Qwen4-exp families; `Qwen2.5-0.5B-Instruct` is the one tried so far.
- The operator vouches for the content of `--model-dir`: every checkpoint in it is trusted. A request can only name a direct subdirectory.
- Without `--device cuda`, a checkpoint runs on the optimized CPU Provider, on every hardware thread (`MAGNETAR_CPU_THREADS` sets another number). On four cloud cores, `Qwen2.5-0.5B-Instruct` takes about 7 s to load, 1.5 GB of memory and 30 ms per token.
- A model answers up to `--max-active-sessions` requests at once; the others wait. `--max-concurrent-requests` bounds how many.
- `max_tokens` (512 when absent), `temperature`, `top_p`, `seed` and `stop` are followed. The answer is greedy when `temperature` is absent or `0`; otherwise it changes from one request to the next unless `seed` is set. The other defaults of `generation_config.json` are not applied, only its end tokens.
- `/v1/embeddings` refuses a checkpoint: the Runtime computes no embeddings.

### Answering several requests at once

Up to four requests of a checkpoint advance together, one token each at a time. `--max-active-sessions` sets another number; with 1, each answer ends before the next one starts:

```bash
magnetar-server --model-dir ~/models --max-active-sessions 1
```

- The first token of a request does not wait for the end of the answers before it.
- Where the model allows it, one computation gives the next token of every answer in progress. The clients together then get more tokens per second, though each gets fewer than alone. `GET /api/models/status` says how many answers one computation advances (`decode_passes.answers`), and why when it is one (`alone_because`). So does the log when the checkpoint is loaded.
- A long prompt is read 256 tokens at a time, so that the other answers go on between two parts. A model that cannot do that (recurrent state, for example) reads each prompt in one go.
- Among the requests that wait, those that stream go first. A request that waited long enough passes anyway.
- Each request being answered has its own memory for its prompt and its answer (about 25 KB per token for `Qwen2.5-0.5B-Instruct`), reserved for its whole `max_tokens`. When a GPU has no room for one more, the request waits until another ends. In host memory nothing is refused: count what four requests can take, or allow fewer.
- An answer does not depend on the others.

Measured with `Qwen2.5-0.5B-Instruct`, one run each unless said otherwise:

| | One at a time | Four at once |
|---|---|---|
| First token of a client that comes during a long answer, RTX 3060 | 2.04 s | 0.05 s |
| The same on four cloud cores, two at once | 3.9 s | 0.2 s |
| Longest pause of the long answer meanwhile, RTX 3060 | none | 0.05 s |
| A lone client's first token, 720-token prompt, RTX 3060 | 76 ms | 96 ms |
| The same with 2,080 tokens | 479 ms | 307 ms |
| A lone client's 676-token prompt on four cloud cores (median of 5) | 3.5 s | 4.2 s |

Pieces of text per second for all clients together, long answers, medians of 5:

| Clients | RTX 3060, in turn | RTX 3060, one computation | Four cloud cores, in turn | Four cloud cores, one computation |
|---|---|---|---|---|
| 1 | 233 | 232 | 31 | 34 |
| 2 | 235 | 305 | 29 | 47 |
| 4 | 234 | 463 | 30 | 81 |
| 8 | 184 | 474 | 27 | 105 |

### Guessing the next tokens

Off by default. With `--max-draft-tokens`, the server guesses the next tokens of an answer from the text so far and checks several in one computation. An answer that copies or repeats text comes faster; the answer itself does not change.

```bash
magnetar-server --model-dir ~/models --max-draft-tokens 7
```

- A token is guessed when the last three appeared earlier in the conversation or the answer: rewriting code, quoting, filling a form. A text that repeats nothing gains nothing.
- It serves a client that is alone. While several answers advance, they share a computation instead, which gains more, and none is guessed.
- A request with an output constraint is answered without guesses, and so is a model that cannot check them: the log says so (`answered without guesses`).
- `usage.completion_tokens_details` has the tokens guessed right (`accepted_prediction_tokens`) and wrong (`rejected_prediction_tokens`). Unlike OpenAI's, the wrong ones are not counted in `completion_tokens`.

Tokens per second with `Qwen2.5-0.5B-Instruct` on four cloud cores, medians of 3 (lowest and highest):

| Request | No guess | Up to 4 | Up to 7 |
|---|---|---|---|
| Rewrite a Python class | 34.6 (28.9–37.0) | 68.0 (62.7–74.6) | 68.6 (65.1–82.1) |
| Turn a list into JSON | 33.4 (29.7–33.7) | 36.4 (35.1–37.2) | 35.9 (33.3–40.5) |
| Write a story | 34.5 (32.7–38.4) | 31.6 (28.7–34.3) | 34.7 (30.1–39.4) |
| Four of these at once, prompts included | 57.9 (57.4–59.3) | 60.5 (49.3–63.4) | 54.4 (50.5–59.9) |

A client that arrives while the class is being rewritten gets its first token after 267 ms without guesses and 334 ms with up to 7.

On an RTX 3060, guesses make copied text faster and everything else slower. Medians of 5:

| Request | No guess | Up to 4 | Up to 7 |
|---|---|---|---|
| Rewrite a Python class | 226.6 (225.5–228.2) | 285.9 (282.0–292.1) | 325.1 (307.5–341.7) |
| Turn a list into JSON | 229.6 (227.6–230.3) | 197.4 (193.1–199.3) | 201.3 (199.8–205.8) |
| Write a story | 235.0 (234.8–235.6) | 221.8 (221.1–222.2) | 215.1 (214.1–216.5) |
| Four of these at once, prompts included | 354.5 (316.8–358.5) | 314.8 (298.0–339.4) | 287.7 (275.1–307.6) |

There, a client that arrives while the class is being rewritten waits 171 ms for its first token with up to 7 guesses, against 33 ms without. Turn guesses on for a GPU only if most answers copy their prompt.

### Running on an NVIDIA GPU

```bash
cargo run --release --features cuda -- --model-dir ~/models --device cuda
```

- The build needs no CUDA files. Running needs an NVIDIA driver, and `libnvrtc` of the CUDA 13 toolkit, which compiles the GPU's kernels when the server starts.
- On an RTX 3060, `Qwen2.5-0.5B-Instruct` takes 4 ms per token and 1.4 GB of GPU memory, given back when it is unloaded. The server takes about 20 s to start, 35 s the first time on a machine, and the model 11 s to load.
- The server refuses to start when it can use no GPU: it never falls back to the CPU.
- Every checkpoint runs on the first GPU that the driver shows; `CUDA_VISIBLE_DEVICES` chooses another. `qwen-test` stays on the CPU.
- The published binaries and the Docker image are built without this feature.

### Trying kernels while idle

Off by default. With `--kernel-tuning`, the server compares precompiled kernels that you supply with those that serve a checkpoint, while that checkpoint has no request. One that is faster replaces the kernel that serves, until the model is unloaded.

```bash
magnetar-server --model-dir ~/models --device cuda --kernel-tuning /srv/kernels/tuning.json
```

```json
{
  "model": "qwen2.5-0.5b-instruct",
  "kernels": "bundles",
  "candidates": ["sha256:<manifest digest>"],
  "trust_store": "trust.yaml",
  "publisher": "acme",
  "suite": "kernel-bundle-bench@1",
  "profile": { "name": "baseline-correctness", "version": 1 },
  "prompts": ["Write a short story about the sea."]
}
```

| Field | Meaning |
| :--- | :--- |
| `kernels` | Directory holding, for each candidate, `<digest>.tar` (the bundle), `<digest>.signature.json` (its publisher's signature) and `<digest>.evidence.json` (what a test bench found). Paths are relative to the directory of this file |
| `candidates` | The kernels to try, in order, all for one operator |
| `trust_store`, `publisher` | The keys you trust, and the publisher whose kernels may run |
| `suite`, `profile` | The bench whose evidence you accept |
| `prompts` | What is generated to compare two kernels, as plain text without the chat template |
| `max_tokens` | Tokens generated for each prompt: `16` when absent, at least `2` |
| `idle_seconds` | How long the checkpoint must have had no request: `5` when absent |
| `budget` | `compute_seconds` (`600`), `memory_mib` (`1024`) and `elapsed_seconds` (`86400`): the tuning stops at the first one spent |

- The Runtime decides. It takes a kernel only if its publisher is trusted, it is allowed and it is qualified, and lets it serve only if it gives the same tokens and is at least 10 % faster per token, without a regression above 2 % elsewhere. A smaller gain is logged and changes nothing. The [Magnetar guide](https://github.com/astorise/Magnetar/blob/main/docs/architecture/kernel-artifact-sources.md) describes the files and the rules.
- A request that arrives during a measurement waits until it ends: at most three generations of the prompts. Keep them short.
- Only the CUDA Provider takes kernels, so the server refuses to start with another device, as it does when `model` is not in the model directory or a file cannot be read. If the Runtime refuses the kernels, the server logs why and the checkpoint serves without them.
- The files are read once, when the server starts. The outcome is in the logs, but not why a kernel was rejected at its first comparison. Nothing watches a kernel after it was chosen, and the choice is not kept: the next load of the model starts again.
- No kernel faster than the built-in ones is known yet, so expect a tuning to change nothing.

### Sessions, Cancellation & Admission

- Every inference request executes through its own `magnetar-runtime` session, which its answer names in the `x-magnetar-session-id` header, as the logs do. A request to a checkpoint may wait for others, and the Runtime opens its session only then: the header has an id of the server, and `recent_generations` in `GET /api/system` gives the Runtime's `runtime_session_id` for the last 32 generations that the Runtime answered, with `cancelled` when the client had left. A generation that fails has no entry, because its Runtime session id is not returned with the error. A request whose client left while it was queued has no entry either, since the Runtime never opened its session: a stream of it is counted in `cancelled_session_ids`, a non-streaming one is counted nowhere. Each generation on a checkpoint that ends logs `generation ended` at INFO, with both ids, `cancelled` and the model.
- Dropping a streaming connection mid-generation cancels that runtime session; a checkpoint stops at its next token, and does so for a non-streaming request too. Cancelled streams are counted in `GET /api/system` (`cancelled_requests`, `cancelled_session_ids`) and exposed as `magnetar_server_cancelled_requests_total` in `GET /metrics`. These counters do not count a non-streaming request whose client left: it is marked `cancelled: true` in `recent_generations` only.
- With `--max-concurrent-requests N`, inference requests beyond `N` in flight are rejected with HTTP `429` and an OpenAI error envelope.

### Output constraints

`POST /v1/chat/completions` accepts an OpenAI `response_format` (`{"type":"text"}` or `{"type":"json_schema","json_schema":{"schema":{...}}}`) and a `regex` extension. Both map to the `magnetar-runtime` precompiled output constraint: every generated token must keep the output on the grammar. Without either field the output is unchanged.

```bash
# Regex: the whole completion must match [a-z]{4}
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"regex":"[a-z]{4}"}'

# JSON Schema (enum over literal values)
curl http://127.0.0.1:11434/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{"model":"qwen-test","messages":[{"role":"user","content":"Hello!"}],"response_format":{"type":"json_schema","json_schema":{"schema":{"enum":[1,2]}}}}'
```

- Regex supports literals, `[...]` classes with ranges and `\d \w \s`, alternation, groups, `?`, `*`, `+` and `{m,n}`. JSON Schema supports `object`, `string`, `integer`, `number`, `boolean`, `null`, `array` (single `items`), and `enum`/`const`. Anything else (for example `.` or a schema `pattern`) returns `400` with code `unsupported_output_constraint`; a malformed grammar returns `400` with `invalid_output_constraint`. A constrained request never falls back to unconstrained output.
- `response_format` types other than `text` and `json_schema`, and setting both `response_format` and `regex`, return `400`.
- Limitation: `qwen-test` generates at most 4 new tokens per turn, and the server does not check that the output reached an accepting state. A grammar that cannot complete within that budget returns the prefix produced, with `finish_reason: "stop"`.

## Updating Magnetar

`magnetar-runtime`, the Hugging Face loader, the safetensors format and the CPU Provider move together. Take the commits of the last three from `repositories.lock` in the Magnetar commit chosen for `magnetar-runtime`, and set each of them everywhere it appears in `Cargo.toml`, the `[patch]` sections included: those give the modules the same Magnetar crates as the server.

`fixtures/qwen-real.component.wasm` is a copy of `magnetar-runtime/fixtures/components/qwen-real.component.wasm` at the pinned `magnetar-runtime` commit. A pin update takes the `.wasm` file and its `.magnetar-component.yaml` from the same commit: the Runtime accepts that one Component, by digest. With another one, loading `qwen-test` still answers `200`, but every generation fails with `DigestMismatch`.

## Release Artifacts & Docker

Tagging a release (`git tag v0.1.0 && git push origin v0.1.0`) builds and publishes:

- **Prebuilt binaries** (named for both direct use and Tauri `externalBin` sidecar bundling, plus `.tar.gz`/`.zip` archives and `SHA256SUMS.txt`):
  - Linux x64 (`x86_64-unknown-linux-gnu`)
  - Linux ARM64 (`aarch64-unknown-linux-gnu`)
  - macOS Apple Silicon (`aarch64-apple-darwin`)
  - macOS Intel (`x86_64-apple-darwin`)
  - Windows x64 (`x86_64-pc-windows-msvc`)
  - Android ARM64 (`aarch64-linux-android`)
- **Multi-arch Docker image** (`linux/amd64`, `linux/arm64`) on GHCR:
  ```bash
  docker run -p 11434:11434 ghcr.io/astorise/magnetar-server:latest
  ```
