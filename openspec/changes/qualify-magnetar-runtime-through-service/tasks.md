## 1. Runtime pin and baseline
- [x] 1.1 Pin `magnetar-runtime` to Magnetar `main` (`af04399d`); `cargo test --workspace` passes (5 existing HTTP tests).
- Pin log: `af04399d` → `6bb1202` (renovate PR #20) → `529d7548` (this change; Magnetar `main` at PR #426, includes the PR #423 OpenSpec archiving of `attribute-redacted-inference-costs` and `operate-paged-kv-storage` and the PR #425 runtime refactor). `cargo check --locked --all-targets` and the full test suite pass on `529d7548`.
- Pin log: `ad951585` → `9df27e50` (Magnetar `main` at PR #789). The Runtime accepts one Qwen Component, by digest, and Magnetar has rebuilt it since (contract 1.21), so `fixtures/qwen-real.component.wasm` moves with the pin. With the pin alone, 12 of the 18 tests failed: loading answered `200` and every generation answered `500` with `DigestMismatch`. All 18 pass with both.
- Pin log: `9df27e50` → `35452b18` (Magnetar `main` at PR #793). The Qwen Component and the module pins are the same. The last event of a generation now carries text, which the server forwards.
- Pin log: `35452b18` → `8517bcd8` (head of Magnetar PR #798, on top of PRs #783, #787 and #788: kernel signatures and evidence read from files). The Qwen Component is the same.
- Pin log: `8517bcd8` → `f8d96d36` (Magnetar `main` at PR #798). The Qwen Component and the module pins are the same.
- Pin log: `f8d96d36` → `d210df4c` (head of Magnetar PR #803: the result of a generation names its session). The Qwen Component and the module pins are the same.
- Pin log: `d210df4c` → `2f8fbd75` (Magnetar `main` at PR #813: sessions served as they arrive, and a request that finds the Device full begins again later). The Qwen Component is the same. The CUDA Provider moves to `7b4a706` (branch `claude/report-a-full-device`), which tells a full Device from any other failure.

## 2. A05 conformance through the service (Magnetar `connect-production-cli-and-service`)
- [x] 2.1 Positive: N=4 concurrent chat requests on one resident model each return a complete, distinct completion, and `active_requests` settles to 0 (`tests/service_conformance.rs`). Reference CPU and the Qwen fixture only. On a checkpoint: `concurrent_requests_keep_their_answers_and_their_sessions` (`tests/checkpoint_service.rs`) compares six answers, greedy and sampled, streamed or not, with those of the Runtime's API. It passes on a tiny checkpoint in CI, and on `Qwen2.5-0.5B-Instruct` on the CPU (run by hand with `MAGNETAR_TEST_CHECKPOINT`).
- [x] 2.2 Failure: filesystem paths, `file://` and `https://` model references are rejected with a 4xx on `/api/models/load` and `/v1/chat/completions`, and none is registered as loaded (`tests/service_conformance.rs`). A valid checkpoint outside `--model-dir` is refused too, by path or through `..` (`only_the_model_directory_is_served`).
- [x] 2.3 Admission limits: the server has no configurable concurrency or queue bound, so "exceeds admission limits" cannot be tested yet. Add a bound (config flag) that returns 429 with an OpenAI error envelope, then test it. Done: `--max-concurrent-requests` / `MAGNETAR_MAX_CONCURRENT_REQUESTS` bounds in-flight inference requests via a semaphore; excess requests get 429 `rate_limit_error` / `admission_limit_exceeded`. Test: `admission_limit_returns_429_and_releases_permit` (`tests/service_conformance.rs`).
- [x] 2.4 Cancellation attribution: `implement-openai-http-server` 4.1 is ticked for "cancellation on disconnect", but no test in `tests/` exercises it. Add one: drop an SSE stream and verify the Runtime session is cancelled and `active_requests` returns to 0. Done: each request now runs through its own `FirstNativeChatSession`; on disconnect the bridge calls `cancel()` on that exact session (recorded in `/api/system` `cancelled_requests` / `cancelled_session_ids` and `/metrics`). Test: `dropping_sse_stream_cancels_its_runtime_session`. Note: at pin `af04399` the public `turn()` API runs a generation to completion on the calling thread, so the cancel lands after the turn returns; interrupting a decode mid-flight needs the serving loop (task 3.1).
- [x] 2.5 Per-session attribution: each stream and cancellation is attributed to its own Runtime session id, visible in a response field or a log line. Done: streaming responses carry `x-magnetar-session-id`; open/close/cancel are logged with the session id; cancellations are listed in `/api/system`. Test: `each_stream_has_its_own_runtime_session_id`. For a checkpoint, the header has an id of the server, which `recent_generations` in `/api/system` resolves to the session that the Runtime names in its result (test of 2.1).

## 3. Production wiring of Runtime features (opt-in, off by default)
Each item below depends on Magnetar tasks that must be ticked on Magnetar `main` first, and on a `magnetar-runtime` pin that includes them (see the rule in section 5):
- 3.1: `serve-continuous-batches-with-qos` 2.1, 4.1, 5.1 and a public serving entry point.
- 3.2: `enforce-precompiled-output-constraints` 2.1.
- 3.3: `reuse-compatible-prefixes-in-batches` 2.1.
- 3.4: `verify-speculative-and-mtp-generation` 2.3.
- 3.5: `multiplex-models-and-lora-adapters` 2.1 and 3.1.

- [ ] 3.1 Continuous batching (Magnetar `serve-continuous-batches-with-qos` 2.1, 4.1, 5.1): route concurrent requests through the Runtime serving loop instead of one `run_first_native_generation` per request, with isolated KV and per-session cancellation. Needs the Runtime serving entry point to be public; open a Magnetar issue if it is not.
  - 2026-12-30: `--max-active-sessions` does this for checkpoints (change `answer-several-requests-at-once`). Not ticked: the Magnetar tasks it names are still open, and the built-in fixture model answers each request on its own.
- [ ] 3.2 Output constraints: expose `response_format` (JSON Schema) and a regex/grammar field on `/v1/chat/completions`, mapped to the Runtime constraint API, with unsupported constraints returning a structured error and no unconstrained fallback.
  - Implemented on the `magnetar-runtime` pin `7a410bf5` (`turn_with_parameters`, `OutputConstraint::regex` / `json_schema`). Verified: `tests/output_constraints.rs` (6 tests: constrained regex non-streaming and streaming match the pattern, json_schema enum output is one of the values, unsupported and malformed constraints return 400, `text` format equals no format). Mutation check: ignoring the constraint fails the three constrained-output tests. `cargo fmt --check`, `clippy -D warnings` and `cargo test --workspace` pass.
  - Not ticked: the preamble of this section requires Magnetar `enforce-precompiled-output-constraints` 2.1 to be ticked on Magnetar `main`; it is unticked at the pin `7a410bf5`. Tick this item once that is ticked upstream.
  - Known limit: the fixture generates at most 4 tokens, and a grammar not completed within that budget returns the unvalidated prefix (see README, "Output constraints").
- [ ] 3.3 Prefix reuse: expose the sharing scope (per tenant/session) and report cached-token counts in `usage`.
- [ ] 3.4 Speculation: expose the speculation settings and drafted/accepted counts in `usage`.
- [ ] 3.5 Adapters and multiple models: expose adapter selection per request and resident-model quotas on `/api/models/load`.

## 4. Qualification (needs hardware or an owner decision, tracked for Magnetar)
- [ ] 4.1 Run the service against a real checkpoint on the CI GPU runner and record tail latency, total memory and downstream quality (Magnetar `*` 4.4/6.4 campaigns).
- [x] 4.2 Windows and macOS runs of the conformance tests: confirmed in the CI matrix — run 50739400055 on merge commit `a649983` ran `cargo test --locked --all-targets --all-features` (which includes `tests/service_conformance.rs`) green on `ubuntu-latest`, `windows-latest` and `macos-latest`.
- [ ] 4.2b ARM runs of the conformance tests: no ARM runner exists in the CI matrix; needs an owner decision or a self-hosted ARM runner.
- [ ] 4.3 SBOM, licenses and provenance for the release binaries and the Docker image.

## 5. Gates moved from Magnetar (carried here, not closed)
Each task keeps its Magnetar change and number. Evidence belongs to the service run on the target hardware; findings go back to Magnetar as issues.

Dependencies: a gate below can only be run once the Magnetar-side tasks listed under
"Depends on" are ticked in that change on Magnetar `main`, and the `magnetar-runtime` pin
in `Cargo.toml` includes the commit that ticks them. Before starting a gate, read the
source change in Magnetar (`openspec/changes/<change>/tasks.md`) and check the list is
still accurate. If a dependency is not ticked, do not start the gate; open or update a
Magnetar issue instead.

### 5.1 `attribute-redacted-inference-costs`
Depends on (Magnetar `attribute-redacted-inference-costs`, open at the time of the move): `1.1` Reconcile A06, D01 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned

Update 2026-12-21: the source change is archived on Magnetar `main`
(`openspec/changes/archive/2026-12-20-attribute-redacted-inference-costs`, PR #423) with
`1.1`-`1.3` ticked; the list above was re-checked against the archived `tasks.md` and is
still accurate. Implemented there: A06 phase attribution (`magnetar-runtime/src/phase_attribution.rs`,
opt-in via `ProductionLoadedModel::enable_phase_attribution`, disabled by default; unit and
feature-gated integration tests exist but were not executed at archive time) and D01
(`tools/cache-policy-sim`); no WIT change. The pin bump to `529d7548` in this change includes
the ticking commits, so the gates below are startable; each still needs its own evidence
(Magnetar-workspace runs on Windows/macOS, the `arc-gpu-magnetar` hardware campaigns, owner
decisions) before it can be ticked — none is ticked by the pin bump alone.

- [ ] 5.1.1 [attribute-redacted-inference-costs 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.1.2 [attribute-redacted-inference-costs 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.1.3 [attribute-redacted-inference-costs 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.1.4 [attribute-redacted-inference-costs 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.1.5 [attribute-redacted-inference-costs 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.1.6 [attribute-redacted-inference-costs 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.1.7 [attribute-redacted-inference-costs 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.2 `cache-and-optimize-prepared-graphs`
Depends on (Magnetar `cache-and-optimize-prepared-graphs`, open at the time of the move): `1.1` Reconcile C02, C03 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `3.1` Implement C03: The graph pipeline SHALL type/layout-check propagation, constant folding, d

- [ ] 5.2.1 [cache-and-optimize-prepared-graphs 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.2.2 [cache-and-optimize-prepared-graphs 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.2.3 [cache-and-optimize-prepared-graphs 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.2.4 [cache-and-optimize-prepared-graphs 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.2.5 [cache-and-optimize-prepared-graphs 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.2.6 [cache-and-optimize-prepared-graphs 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.2.7 [cache-and-optimize-prepared-graphs 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.3 `connect-production-cli-and-service`
Depends on (Magnetar `connect-production-cli-and-service`, open at the time of the move): `1.1` Reconcile A05 with the existing contracts linked in proposal.md and record the exact initi; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement A05: The CLI and an external minimal service SHALL use the existing Runtime Infe; `2.2` Add the positive conformance case: when N authorized requests load a real model and genera; `2.3` Add the failure/isolation case: when a client requests an unauthorized model path or excee

- [ ] 5.3.1 [connect-production-cli-and-service 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.3.2 [connect-production-cli-and-service 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.3.3 [connect-production-cli-and-service 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.3.4 [connect-production-cli-and-service 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.3.5 [connect-production-cli-and-service 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.3.6 [connect-production-cli-and-service 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.3.7 [connect-production-cli-and-service 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.4 `enforce-local-multigpu-and-expert-placement`
Depends on (Magnetar `enforce-local-multigpu-and-expert-placement`, open at the time of the move): `1.1` Reconcile G05, G06 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `1.4` Concrete contract migration: reconcile `multi-device-placement` / "Multi-Device Placement; `2.1` Implement G05: Production multi-GPU profiles SHALL enforce versioned layer/tensor placemen; `2.2` Add the positive conformance case: when a real model is partitioned across distinct local; `2.3` Add the failure/isolation case: when a Device is lost or a required peer link/collective i; `2.4` Confirm in CI whether the GeForce RTX 3060 pair has peer access (log `cuDeviceCanAccessPee; `3.1` Implement G06: Multi-GPU MoE SHALL qualify expert placement, duplication and load balancin; `3.2` Add the positive conformance case: when a real multi-GPU MoE workload changes expert deman; `3.3` Add the failure/isolation case: when rebalancing would violate affinity or exceed link/mem

- [ ] 5.4.1 [enforce-local-multigpu-and-expert-placement 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.4.2 [enforce-local-multigpu-and-expert-placement 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.4.3 [enforce-local-multigpu-and-expert-placement 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.4.4 [enforce-local-multigpu-and-expert-placement 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.4.5 [enforce-local-multigpu-and-expert-placement 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.4.6 [enforce-local-multigpu-and-expert-placement 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.4.7 [enforce-local-multigpu-and-expert-placement 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.5 `enforce-precompiled-output-constraints`
Depends on (Magnetar `enforce-precompiled-output-constraints`, open at the time of the move): `1.1` Reconcile E10 with the existing contracts linked in proposal.md and record the exact initi; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement E10: JSON Schema, regex and grammar constraints SHALL compile outside token disp; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement E10: JSON Schema, regex and grammar constraints SHALL compile outside token disp

- [ ] 5.5.1 [enforce-precompiled-output-constraints 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.5.2 [enforce-precompiled-output-constraints 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.5.3 [enforce-precompiled-output-constraints 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.5.4 [enforce-precompiled-output-constraints 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.5.5 [enforce-precompiled-output-constraints 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.5.6 [enforce-precompiled-output-constraints 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.5.7 [enforce-precompiled-output-constraints 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.6 `evaluate-iree-provider-compilation`
Depends on (Magnetar `evaluate-iree-provider-compilation`, open at the time of the move): `1.1` Reconcile C07 with the existing contracts linked in proposal.md and record the exact initi; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement C07: IREE/MLIR graph compilation SHALL be an opt-in Provider experiment with a b; `2.2` Add the positive conformance case: when a supported graph is compiled in the experiment, v; `2.3` Add the failure/isolation case: when the compiler cannot represent an operator or yields n

- [ ] 5.6.1 [evaluate-iree-provider-compilation 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.6.2 [evaluate-iree-provider-compilation 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.6.3 [evaluate-iree-provider-compilation 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.6.4 [evaluate-iree-provider-compilation 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.6.5 [evaluate-iree-provider-compilation 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.6.6 [evaluate-iree-provider-compilation 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.6.7 [evaluate-iree-provider-compilation 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.7 `execute-and-cache-moe-experts`
Depends on (Magnetar `execute-and-cache-moe-experts`, open at the time of the move): `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `2.1` Implement F02: MoE Components SHALL represent router, top-k, expert/shared-expert graphs a; `2.2` Add the positive conformance case: when a real MoE checkpoint performs prefill and multi-s; `2.3` Add the failure/isolation case: when routing produces invalid expert identities or insuffi; `3.1` Implement F05: MoE expert caching SHALL use validated traces, hot-layer pinning and top-k; `3.2` Add the positive conformance case: when a real expert access distribution drives a fixed-b; `3.3` Add the failure/isolation case: when routing shifts abruptly or prefetched experts are unu; `4.1` Implement B09: Providers SHALL qualify grouped quantized expert GEMM and fused dispatch/ga; `4.2` Add the positive conformance case: when a supported top-k expert batch executes, verify ou; `4.3` Add the failure/isolation case: when expert routing is empty, skewed or contains unsupport

- [ ] 5.7.1 [execute-and-cache-moe-experts 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.7.2 [execute-and-cache-moe-experts 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.7.3 [execute-and-cache-moe-experts 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.7.4 [execute-and-cache-moe-experts 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.7.5 [execute-and-cache-moe-experts 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.7.6 [execute-and-cache-moe-experts 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.7.7 [execute-and-cache-moe-experts 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.8 `execute-direct-quantized-weights`
Depends on (Magnetar `execute-direct-quantized-weights`, open at the time of the move): `1.1` Reconcile B03, B04 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement B03: Providers SHALL compute directly from validated Q8_0 and then Q4_K/Q5_K pac; `2.3` Add the failure/isolation case: when a block is truncated or quantization metadata is inco; `3.1` Implement B04: Qualified GPTQ/AWQ profiles SHALL validate packing, group sizes, scales, ze; `3.2` Add the positive conformance case: when a declared GPTQ or AWQ checkpoint completes genera; `3.3` Add the failure/isolation case: when a group layout or calibration profile is unsupported,

- [ ] 5.8.1 [execute-direct-quantized-weights 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.8.2 [execute-direct-quantized-weights 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.8.3 [execute-direct-quantized-weights 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.8.4 [execute-direct-quantized-weights 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.8.5 [execute-direct-quantized-weights 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.8.6 [execute-direct-quantized-weights 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.8.7 [execute-direct-quantized-weights 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.9 `execute-native-half-precision`
Depends on (Magnetar `execute-native-half-precision`, open at the time of the move): `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `2.1` Implement B01: Validated profiles SHALL preserve F16/BF16 weights, activations, intermedia; `2.2` Add the positive conformance case: when a qualified half-precision checkpoint generates mu; `2.3` Add the failure/isolation case: when a required operator lacks the selected dtype, verify; `3.1` Implement B02: The CUDA Provider SHALL implement qualified FP16/BF16 MatMul/GEMM using sup; `3.2` Add the positive conformance case: when aligned and tail-shaped matrices execute on suppor; `3.3` Add the failure/isolation case: when the Device SM, alignment or precision is unsupported,

- [ ] 5.9.1 [execute-native-half-precision 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.9.2 [execute-native-half-precision 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.9.3 [execute-native-half-precision 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.9.4 [execute-native-half-precision 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.9.5 [execute-native-half-precision 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.9.6 [execute-native-half-precision 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.9.7 [execute-native-half-precision 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.10 `explore-checkpoint-native-low-precision`
Depends on (Magnetar `explore-checkpoint-native-low-precision`, open at the time of the move): `1.1` Reconcile B05 with the existing contracts linked in proposal.md and record the exact initi; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement B05: FP8, MXFP4, INT8 and trained low-bit alternatives SHALL remain profile-gate; `2.2` Add the positive conformance case: when a matching checkpoint and Device are available for; `2.3` Add the failure/isolation case: when the checkpoint or hardware does not support the reque

- [ ] 5.10.1 [explore-checkpoint-native-low-precision 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.10.2 [explore-checkpoint-native-low-precision 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.10.3 [explore-checkpoint-native-low-precision 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.10.4 [explore-checkpoint-native-low-precision 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.10.5 [explore-checkpoint-native-low-precision 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.10.6 [explore-checkpoint-native-low-precision 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.10.7 [explore-checkpoint-native-low-precision 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.11 `explore-multimodal-and-embedding-components`
Depends on (Magnetar `explore-multimodal-and-embedding-components`, open at the time of the move): `1.1` Reconcile F07 with the existing contracts linked in proposal.md and record the exact initi; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement F07: Vision-first multimodal, embedding and reranking experiments SHALL declare; `2.2` Add the positive conformance case: when a supported real model consumes authorized media o; `2.3` Add the failure/isolation case: when media access is unauthorized or its shape/operator is

- [ ] 5.11.1 [explore-multimodal-and-embedding-components 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.11.2 [explore-multimodal-and-embedding-components 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.11.3 [explore-multimodal-and-embedding-components 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.11.4 [explore-multimodal-and-embedding-components 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.11.5 [explore-multimodal-and-embedding-components 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.11.6 [explore-multimodal-and-embedding-components 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.11.7 [explore-multimodal-and-embedding-components 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.12 `export-and-import-versioned-inference-state`
Depends on (Magnetar `export-and-import-versioned-inference-state`, open at the time of the move): `1.1` Reconcile D10, G07 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement D10: Local serialization SHALL capture a consistent committed token boundary and

- [ ] 5.12.1 [export-and-import-versioned-inference-state 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.12.2 [export-and-import-versioned-inference-state 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.12.3 [export-and-import-versioned-inference-state 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.12.4 [export-and-import-versioned-inference-state 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.12.5 [export-and-import-versioned-inference-state 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.12.6 [export-and-import-versioned-inference-state 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.12.7 [export-and-import-versioned-inference-state 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.13 `keep-sampling-on-device`
Depends on (Magnetar `keep-sampling-on-device`, open at the time of the move): `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.2` Add the positive conformance case: when a seeded multi-step generation uses device samplin

- [ ] 5.13.1 [keep-sampling-on-device 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.13.2 [keep-sampling-on-device 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.13.3 [keep-sampling-on-device 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.13.4 [keep-sampling-on-device 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.13.5 [keep-sampling-on-device 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.13.6 [keep-sampling-on-device 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.13.7 [keep-sampling-on-device 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.14 `multiplex-models-and-lora-adapters`
Depends on (Magnetar `multiplex-models-and-lora-adapters`, open at the time of the move): `1.1` Reconcile F06, F08 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement F06: LoRA/QLoRA inference SHALL validate base-model and target-module compatibil; `2.2` Add the positive conformance case: when concurrent authorized sessions use distinct compat; `3.1` Implement F08: Runtime SHALL manage multiple Model Instances with explicit warmup, per-mod; `3.2` Add the positive conformance case: when multiple real models share admitted local resource

- [ ] 5.14.1 [multiplex-models-and-lora-adapters 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.14.2 [multiplex-models-and-lora-adapters 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.14.3 [multiplex-models-and-lora-adapters 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.14.4 [multiplex-models-and-lora-adapters 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.14.5 [multiplex-models-and-lora-adapters 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.14.6 [multiplex-models-and-lora-adapters 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.14.7 [multiplex-models-and-lora-adapters 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.15 `operate-budgeted-weight-residency`
Depends on (Magnetar `operate-budgeted-weight-residency`, open at the time of the move): `1.1` Reconcile D02, D03, D04, D05, D11 with the existing contracts linked in proposal.md and re; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `4.1` Implement D04: Streaming SHALL read only authorized validated local artifact ranges throug

- [ ] 5.15.1 [operate-budgeted-weight-residency 7.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.15.2 [operate-budgeted-weight-residency 7.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.15.3 [operate-budgeted-weight-residency 7.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.15.4 [operate-budgeted-weight-residency 7.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.15.5 [operate-budgeted-weight-residency 7.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.15.6 [operate-budgeted-weight-residency 7.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.15.7 [operate-budgeted-weight-residency 7.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.16 `operate-paged-kv-storage`
Depends on (Magnetar `operate-paged-kv-storage`, open at the time of the move): `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri

Update 2026-12-21: the source change is archived on Magnetar `main`
(`openspec/changes/archive/2026-12-20-operate-paged-kv-storage`, PR #423) with `1.2` ticked;
the list above was re-checked against the archived `tasks.md` and is still accurate.
Implemented there: D06 paged KV pool (`KvPagePool` ledger mode behind `KvCacheManager`,
16-token pages, no WIT surface, no Provider page operations). The archived `tasks.md` records
per-gate residuals that stay open here: 5.16.1 second-workspace conformance, 5.16.2
Windows/macOS/ARM runs + OpenSpec delta validation + explicit hardware-skip record, 5.16.3
mid-write fault injection and production-held read fences (no production path opens fences
yet). The pin bump to `529d7548` in this change includes the ticking commits, so the gates
below are startable; each still needs its own evidence before it can be ticked.

- [ ] 5.16.1 [operate-paged-kv-storage 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.16.2 [operate-paged-kv-storage 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.16.3 [operate-paged-kv-storage 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.16.4 [operate-paged-kv-storage 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.16.5 [operate-paged-kv-storage 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.16.6 [operate-paged-kv-storage 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.16.7 [operate-paged-kv-storage 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.17 `overlap-scheduling-and-batch-replay`
Depends on (Magnetar `overlap-scheduling-and-batch-replay`, open at the time of the move): `1.1` Reconcile E03, E04 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement E03: Runtime scheduling SHALL overlap preparation of batch N+1 with forward exec; `2.2` Add the positive conformance case: when independent schedule preparation overlaps device w; `3.1` Implement E04: Serving SHALL bind CUDA replay to admitted batch classes with bounded paddi; `3.2` Add the positive conformance case: when a request batch fits a qualified replay class, ver

- [ ] 5.17.1 [overlap-scheduling-and-batch-replay 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.17.2 [overlap-scheduling-and-batch-replay 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.17.3 [overlap-scheduling-and-batch-replay 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.17.4 [overlap-scheduling-and-batch-replay 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.17.5 [overlap-scheduling-and-batch-replay 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.17.6 [overlap-scheduling-and-batch-replay 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.17.7 [overlap-scheduling-and-batch-replay 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.18 `propose-tachyon-state-orchestration`
Depends on (Magnetar `propose-tachyon-state-orchestration`, open at the time of the move): `1.1` Reconcile G08, G09, G10 with the existing contracts linked in proposal.md and record the e; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement G08: An optional Tachyon adapter SHALL own inter-node routing, transport, global; `2.2` Add the positive conformance case: when audited and approved interfaces run on real multip; `2.3` Add the failure/isolation case: when transport costs dominate, authorization fails or an i; `3.1` Implement G09: The distributed adapter SHALL coordinate checkpoint/resume, draining, quota; `3.2` Add the positive conformance case: when a node drains or fails after an acknowledged token; `3.3` Add the failure/isolation case: when the source is partitioned, transfer is partial or the; `4.1` Implement G10: Remote memory pooling, external KV and RDMA/NVLink transport experiments SH; `4.2` Add the positive conformance case: when a justified infrastructure profile runs a pooling; `4.3` Add the failure/isolation case: when the link is unavailable, unauthorized or slower than

- [ ] 5.18.1 [propose-tachyon-state-orchestration 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.18.2 [propose-tachyon-state-orchestration 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.18.3 [propose-tachyon-state-orchestration 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.18.4 [propose-tachyon-state-orchestration 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.18.5 [propose-tachyon-state-orchestration 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.18.6 [propose-tachyon-state-orchestration 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.18.7 [propose-tachyon-state-orchestration 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.19 `qualify-additional-model-and-state-families`
Depends on (Magnetar `qualify-additional-model-and-state-families`, open at the time of the move): `1.1` Reconcile F01, F04 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement F01: Model Components and loaders SHALL qualify a second dense family such as Ll; `2.2` Add the positive conformance case: when a declared family profile executes a real checkpoi; `2.3` Add the failure/isolation case: when configuration identifies an unsupported architecture; `3.1` Implement F04: Specialized Components SHALL express MLA, GQA, SWA, sparse attention and KD; `3.2` Add the positive conformance case: when a declared specialized checkpoint generates across; `3.3` Add the failure/isolation case: when a Provider lacks the operator or the state schema is

- [ ] 5.19.1 [qualify-additional-model-and-state-families 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.19.2 [qualify-additional-model-and-state-families 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.19.3 [qualify-additional-model-and-state-families 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.19.4 [qualify-additional-model-and-state-families 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.19.5 [qualify-additional-model-and-state-families 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.19.6 [qualify-additional-model-and-state-families 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.19.7 [qualify-additional-model-and-state-families 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.20 `qualify-fusion-and-optimized-attention`
Depends on (Magnetar `qualify-fusion-and-optimized-attention`, open at the time of the move): `1.1` Reconcile B06, B07 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement B06: Providers SHALL qualify RMSNorm plus residual, RoPE plus QKV, SiLU/SwiGLU p; `2.2` Add the positive conformance case: when a validated fusion pattern is selected, verify fus; `2.3` Add the failure/isolation case: when an alias, layout or shape violates the fusion precond; `3.1` Implement B07: Providers SHALL implement explicitly qualified FlashAttention-style or SDPA; `3.2` Add the positive conformance case: when supported GQA and masking cases execute through a; `3.3` Add the failure/isolation case: when a mask, context length or head arrangement is unsuppo

- [ ] 5.20.1 [qualify-fusion-and-optimized-attention 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.20.2 [qualify-fusion-and-optimized-attention 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.20.3 [qualify-fusion-and-optimized-attention 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.20.4 [qualify-fusion-and-optimized-attention 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.20.5 [qualify-fusion-and-optimized-attention 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.20.6 [qualify-fusion-and-optimized-attention 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.20.7 [qualify-fusion-and-optimized-attention 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.21 `qualify-real-checkpoint-performance`
Depends on (Magnetar `qualify-real-checkpoint-performance`, open at the time of the move): `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `4.1` Implement A03: The qualification matrix SHALL distinguish AVX2, AVX-512, NEON, CUDA SM, gr; `4.2` Add the positive conformance case: when a target machine completes capability probes and r; `6.1` Implement A07: Qualification SHALL compare memory-ladder and fixed-budget split profiles w; `6.2` Add the positive conformance case: when two residency strategies execute under the same to; `6.3` Add the failure/isolation case: when a strategy exceeds the admitted budget or exhausts ca; `7.1` Implement A08: Numerical qualification SHALL include pinned perplexity or targeted task/co; `7.2` Add the positive conformance case: when a lower-precision or alternative model path is eva; `7.3` Add the failure/isolation case: when text looks plausible but the quality threshold is bre

- [ ] 5.21.1 [qualify-real-checkpoint-performance 8.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.21.2 [qualify-real-checkpoint-performance 8.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.21.3 [qualify-real-checkpoint-performance 8.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.21.4 [qualify-real-checkpoint-performance 8.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.21.5 [qualify-real-checkpoint-performance 8.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.21.6 [qualify-real-checkpoint-performance 8.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.21.7 [qualify-real-checkpoint-performance 8.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.22 `quantize-and-tier-kv-storage`
Depends on (Magnetar `quantize-and-tier-kv-storage`, open at the time of the move): `1.1` Reconcile D08, D09 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement D08: Quantized INT8, FP8 or Q4 KV SHALL be enabled only with compatible attentio; `2.2` Add the positive conformance case: when a supported long-context generation uses quantized; `3.1` Implement D09: KV offload/resume across GPU, RAM and SSD SHALL use bounded, completion-awa

- [ ] 5.22.1 [quantize-and-tier-kv-storage 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.22.2 [quantize-and-tier-kv-storage 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.22.3 [quantize-and-tier-kv-storage 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.22.4 [quantize-and-tier-kv-storage 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.22.5 [quantize-and-tier-kv-storage 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.22.6 [quantize-and-tier-kv-storage 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.22.7 [quantize-and-tier-kv-storage 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.23 `reuse-compatible-prefixes-in-batches`
Depends on (Magnetar `reuse-compatible-prefixes-in-batches`, open at the time of the move): `1.1` Reconcile D07, E07 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `2.1` Implement D07: Prefix reuse SHALL use versioned tokenized fingerprints including model, to

- [ ] 5.23.1 [reuse-compatible-prefixes-in-batches 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.23.2 [reuse-compatible-prefixes-in-batches 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.23.3 [reuse-compatible-prefixes-in-batches 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.23.4 [reuse-compatible-prefixes-in-batches 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.23.5 [reuse-compatible-prefixes-in-batches 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.23.6 [reuse-compatible-prefixes-in-batches 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.23.7 [reuse-compatible-prefixes-in-batches 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.24 `run-bounded-external-autotuning`
Depends on (Magnetar `run-bounded-external-autotuning`, open at the time of the move): `1.1` Reconcile C06, C08 with the existing contracts linked in proposal.md and record the exact; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement C06: Autotuning SHALL run outside token dispatch on already-qualified candidates; `3.1` Implement C08: The external Optimization Plane SHALL produce benchmark evidence, signed ar; `3.2` Add the positive conformance case: when a signed campaign result is proposed, verify Runti; `3.3` Add the failure/isolation case: when a recommendation is unsigned, stale, revoked or reque

- [ ] 5.24.1 [run-bounded-external-autotuning 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.24.2 [run-bounded-external-autotuning 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.24.3 [run-bounded-external-autotuning 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.24.4 [run-bounded-external-autotuning 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.24.5 [run-bounded-external-autotuning 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.24.6 [run-bounded-external-autotuning 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.24.7 [run-bounded-external-autotuning 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.25 `select-kernels-from-measured-context`
Depends on (Magnetar `select-kernels-from-measured-context`, open at the time of the move): `1.1` Reconcile C01, C05, C09 with the existing contracts linked in proposal.md and record the e; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `1.4` Concrete contract migration: reconcile `multi-device-placement` / "Kernel Registry Candida; `2.1` Implement C01: Runtime selection SHALL consume qualified real KernelBenchmark evidence thr; `4.1` Implement C09: Operators SHALL be able to pin kernel/plan generations, disable individual

- [ ] 5.25.1 [select-kernels-from-measured-context 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.25.2 [select-kernels-from-measured-context 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.25.3 [select-kernels-from-measured-context 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.25.4 [select-kernels-from-measured-context 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.25.5 [select-kernels-from-measured-context 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.25.6 [select-kernels-from-measured-context 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.25.7 [select-kernels-from-measured-context 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.26 `serve-continuous-batches-with-qos`
Depends on (Magnetar `serve-continuous-batches-with-qos`, open at the time of the move): `1.1` Reconcile E01, E02, E05, E06 with the existing contracts linked in proposal.md and record; `1.2` Confirm upstream exit-gate dependencies, hardware access, checkpoint authorization, numeri; `1.3` Prefer current WIT; if new portable operators/state/results are needed, design a versioned; `2.1` Implement E01: Runtime SHALL admit real production sessions into mixed decode steps with i; `4.1` Implement E05: Runtime SHALL route locally among eligible Model Instances using context le; `5.1` Implement E06: Serving SHALL enforce profile-defined priority, deadlines, fairness, starva

- [ ] 5.26.1 [serve-continuous-batches-with-qos 6.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.26.2 [serve-continuous-batches-with-qos 6.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.26.3 [serve-continuous-batches-with-qos 6.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.26.4 [serve-continuous-batches-with-qos 6.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.26.5 [serve-continuous-batches-with-qos 6.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.26.6 [serve-continuous-batches-with-qos 6.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.26.7 [serve-continuous-batches-with-qos 6.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.27 `verify-speculative-and-mtp-generation`
Depends on (Magnetar `verify-speculative-and-mtp-generation`, open at the time of the move): `1.1` Add `build-extend-graph(cached-token-count, sequence-length)` to `model-component-graph@1.; `1.2` Check `attention` with `T` queries over `cached + T` keys (causal aligned to the last key); `1.3` Report speculation Unsupported for instances whose Component lacks the export.; `2.1` Implement the verify step: extend graph over the last committed token plus `k` drafts, gre; `2.3` Add `GenerationParameters` speculation settings, the instance default, the disable control; `2.4` Capture and replay verify steps for a small set of draft lengths; adaptive length within t; `2.5` Tests: greedy identity with target-only generation (tiny bundle on Reference CPU, real che; `2.6` Campaign: Qwen2.5 and Mistral 7B (`Q8_0`, `Q4_K_M`) on the RTX 3060, code and prose prompt; `3.1` Implement the draft-model source: a second trust-verified Model Instance with tokenizer id; `3.2` Implement stochastic acceptance (rejection sampling) once on-device sampling provides per-; `3.3` Tests: tokenizer mismatch rejected; greedy identity; a statistical test of the output dist; `3.4` Campaign: Qwen2.5-0.5B drafting for a Qwen2.5 7B target (or the nearest available pair), i; `4.1` Add the additive MTP head declaration to the graph contract.; `4.2` Read declared heads' candidates as a draft source; Unsupported for Components without head; `4.3` Qualify on the first Component for a model family that ships MTP heads (DeepSeek-V3 / Qwen; `5.1` cargo fmt/clippy/tests in the Runtime, affected Providers and Components; WIT validation;; `5.2` Document the controls, the exactness guarantee, the measured gains per prompt class and th

- [ ] 5.27.1 [verify-speculative-and-mtp-generation 5.3] Update the roadmap coverage index (E08 for stages 1-2, F03 and E09 for stage 3) only with qualified evidence.
