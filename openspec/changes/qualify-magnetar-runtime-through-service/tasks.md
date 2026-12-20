## 1. Runtime pin and baseline
- [x] 1.1 Pin `magnetar-runtime` to Magnetar `main` (`af04399d`); `cargo test --workspace` passes (5 existing HTTP tests).

## 2. A05 conformance through the service (Magnetar `connect-production-cli-and-service`)
- [x] 2.1 Positive: N=4 concurrent chat requests on one resident model each return a complete, distinct completion, and `active_requests` settles to 0 (`tests/service_conformance.rs`). Reference CPU and the Qwen fixture only.
- [x] 2.2 Failure: filesystem paths, `file://` and `https://` model references are rejected with a 4xx on `/api/models/load` and `/v1/chat/completions`, and none is registered as loaded (`tests/service_conformance.rs`).
- [ ] 2.3 Admission limits: the server has no configurable concurrency or queue bound, so "exceeds admission limits" cannot be tested yet. Add a bound (config flag) that returns 429 with an OpenAI error envelope, then test it.
- [ ] 2.4 Cancellation attribution: `implement-openai-http-server` 4.1 is ticked for "cancellation on disconnect", but no test in `tests/` exercises it. Add one: drop an SSE stream and verify the Runtime session is cancelled and `active_requests` returns to 0.
- [ ] 2.5 Per-session attribution: each stream and cancellation is attributed to its own Runtime session id, visible in a response field or a log line.

## 3. Production wiring of Runtime features (opt-in, off by default)
- [ ] 3.1 Continuous batching (Magnetar `serve-continuous-batches-with-qos` 2.1, 4.1, 5.1): route concurrent requests through the Runtime serving loop instead of one `run_first_native_generation` per request, with isolated KV and per-session cancellation. Needs the Runtime serving entry point to be public; open a Magnetar issue if it is not.
- [ ] 3.2 Output constraints: expose `response_format` (JSON Schema) and a regex/grammar field on `/v1/chat/completions`, mapped to the Runtime constraint API, with unsupported constraints returning a structured error and no unconstrained fallback.
- [ ] 3.3 Prefix reuse: expose the sharing scope (per tenant/session) and report cached-token counts in `usage`.
- [ ] 3.4 Speculation: expose the speculation settings and drafted/accepted counts in `usage`.
- [ ] 3.5 Adapters and multiple models: expose adapter selection per request and resident-model quotas on `/api/models/load`.

## 4. Qualification (needs hardware or an owner decision, tracked for Magnetar)
- [ ] 4.1 Run the service against a real checkpoint on the CI GPU runner and record tail latency, total memory and downstream quality (Magnetar `*` 4.4/6.4 campaigns).
- [ ] 4.2 Windows, macOS and ARM runs of the conformance tests (CI matrix exists; confirm the new tests run in it).
- [ ] 4.3 SBOM, licenses and provenance for the release binaries and the Docker image.
