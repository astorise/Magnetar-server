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

## 5. Gates moved from Magnetar (carried here, not closed)
Each task keeps its Magnetar change and number. Evidence belongs to the service run on the target hardware; findings go back to Magnetar as issues.

### 5.1 `attribute-redacted-inference-costs`
- [ ] 5.1.1 [attribute-redacted-inference-costs 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.1.2 [attribute-redacted-inference-costs 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.1.3 [attribute-redacted-inference-costs 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.1.4 [attribute-redacted-inference-costs 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.1.5 [attribute-redacted-inference-costs 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.1.6 [attribute-redacted-inference-costs 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.1.7 [attribute-redacted-inference-costs 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.2 `cache-and-optimize-prepared-graphs`
- [ ] 5.2.1 [cache-and-optimize-prepared-graphs 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.2.2 [cache-and-optimize-prepared-graphs 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.2.3 [cache-and-optimize-prepared-graphs 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.2.4 [cache-and-optimize-prepared-graphs 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.2.5 [cache-and-optimize-prepared-graphs 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.2.6 [cache-and-optimize-prepared-graphs 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.2.7 [cache-and-optimize-prepared-graphs 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.3 `connect-production-cli-and-service`
- [ ] 5.3.1 [connect-production-cli-and-service 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.3.2 [connect-production-cli-and-service 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.3.3 [connect-production-cli-and-service 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.3.4 [connect-production-cli-and-service 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.3.5 [connect-production-cli-and-service 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.3.6 [connect-production-cli-and-service 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.3.7 [connect-production-cli-and-service 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.4 `enforce-local-multigpu-and-expert-placement`
- [ ] 5.4.1 [enforce-local-multigpu-and-expert-placement 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.4.2 [enforce-local-multigpu-and-expert-placement 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.4.3 [enforce-local-multigpu-and-expert-placement 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.4.4 [enforce-local-multigpu-and-expert-placement 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.4.5 [enforce-local-multigpu-and-expert-placement 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.4.6 [enforce-local-multigpu-and-expert-placement 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.4.7 [enforce-local-multigpu-and-expert-placement 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.5 `enforce-precompiled-output-constraints`
- [ ] 5.5.1 [enforce-precompiled-output-constraints 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.5.2 [enforce-precompiled-output-constraints 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.5.3 [enforce-precompiled-output-constraints 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.5.4 [enforce-precompiled-output-constraints 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.5.5 [enforce-precompiled-output-constraints 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.5.6 [enforce-precompiled-output-constraints 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.5.7 [enforce-precompiled-output-constraints 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.6 `evaluate-iree-provider-compilation`
- [ ] 5.6.1 [evaluate-iree-provider-compilation 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.6.2 [evaluate-iree-provider-compilation 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.6.3 [evaluate-iree-provider-compilation 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.6.4 [evaluate-iree-provider-compilation 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.6.5 [evaluate-iree-provider-compilation 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.6.6 [evaluate-iree-provider-compilation 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.6.7 [evaluate-iree-provider-compilation 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.7 `execute-and-cache-moe-experts`
- [ ] 5.7.1 [execute-and-cache-moe-experts 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.7.2 [execute-and-cache-moe-experts 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.7.3 [execute-and-cache-moe-experts 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.7.4 [execute-and-cache-moe-experts 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.7.5 [execute-and-cache-moe-experts 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.7.6 [execute-and-cache-moe-experts 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.7.7 [execute-and-cache-moe-experts 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.8 `execute-direct-quantized-weights`
- [ ] 5.8.1 [execute-direct-quantized-weights 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.8.2 [execute-direct-quantized-weights 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.8.3 [execute-direct-quantized-weights 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.8.4 [execute-direct-quantized-weights 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.8.5 [execute-direct-quantized-weights 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.8.6 [execute-direct-quantized-weights 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.8.7 [execute-direct-quantized-weights 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.9 `execute-native-half-precision`
- [ ] 5.9.1 [execute-native-half-precision 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.9.2 [execute-native-half-precision 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.9.3 [execute-native-half-precision 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.9.4 [execute-native-half-precision 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.9.5 [execute-native-half-precision 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.9.6 [execute-native-half-precision 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.9.7 [execute-native-half-precision 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.10 `explore-checkpoint-native-low-precision`
- [ ] 5.10.1 [explore-checkpoint-native-low-precision 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.10.2 [explore-checkpoint-native-low-precision 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.10.3 [explore-checkpoint-native-low-precision 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.10.4 [explore-checkpoint-native-low-precision 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.10.5 [explore-checkpoint-native-low-precision 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.10.6 [explore-checkpoint-native-low-precision 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.10.7 [explore-checkpoint-native-low-precision 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.11 `explore-multimodal-and-embedding-components`
- [ ] 5.11.1 [explore-multimodal-and-embedding-components 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.11.2 [explore-multimodal-and-embedding-components 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.11.3 [explore-multimodal-and-embedding-components 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.11.4 [explore-multimodal-and-embedding-components 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.11.5 [explore-multimodal-and-embedding-components 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.11.6 [explore-multimodal-and-embedding-components 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.11.7 [explore-multimodal-and-embedding-components 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.12 `export-and-import-versioned-inference-state`
- [ ] 5.12.1 [export-and-import-versioned-inference-state 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.12.2 [export-and-import-versioned-inference-state 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.12.3 [export-and-import-versioned-inference-state 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.12.4 [export-and-import-versioned-inference-state 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.12.5 [export-and-import-versioned-inference-state 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.12.6 [export-and-import-versioned-inference-state 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.12.7 [export-and-import-versioned-inference-state 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.13 `keep-sampling-on-device`
- [ ] 5.13.1 [keep-sampling-on-device 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.13.2 [keep-sampling-on-device 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.13.3 [keep-sampling-on-device 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.13.4 [keep-sampling-on-device 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.13.5 [keep-sampling-on-device 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.13.6 [keep-sampling-on-device 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.13.7 [keep-sampling-on-device 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.14 `multiplex-models-and-lora-adapters`
- [ ] 5.14.1 [multiplex-models-and-lora-adapters 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.14.2 [multiplex-models-and-lora-adapters 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.14.3 [multiplex-models-and-lora-adapters 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.14.4 [multiplex-models-and-lora-adapters 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.14.5 [multiplex-models-and-lora-adapters 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.14.6 [multiplex-models-and-lora-adapters 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.14.7 [multiplex-models-and-lora-adapters 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.15 `operate-budgeted-weight-residency`
- [ ] 5.15.1 [operate-budgeted-weight-residency 7.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.15.2 [operate-budgeted-weight-residency 7.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.15.3 [operate-budgeted-weight-residency 7.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.15.4 [operate-budgeted-weight-residency 7.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.15.5 [operate-budgeted-weight-residency 7.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.15.6 [operate-budgeted-weight-residency 7.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.15.7 [operate-budgeted-weight-residency 7.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.16 `operate-paged-kv-storage`
- [ ] 5.16.1 [operate-paged-kv-storage 3.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.16.2 [operate-paged-kv-storage 3.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.16.3 [operate-paged-kv-storage 3.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.16.4 [operate-paged-kv-storage 3.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.16.5 [operate-paged-kv-storage 3.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.16.6 [operate-paged-kv-storage 3.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.16.7 [operate-paged-kv-storage 3.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.17 `overlap-scheduling-and-batch-replay`
- [ ] 5.17.1 [overlap-scheduling-and-batch-replay 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.17.2 [overlap-scheduling-and-batch-replay 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.17.3 [overlap-scheduling-and-batch-replay 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.17.4 [overlap-scheduling-and-batch-replay 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.17.5 [overlap-scheduling-and-batch-replay 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.17.6 [overlap-scheduling-and-batch-replay 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.17.7 [overlap-scheduling-and-batch-replay 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.18 `propose-tachyon-state-orchestration`
- [ ] 5.18.1 [propose-tachyon-state-orchestration 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.18.2 [propose-tachyon-state-orchestration 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.18.3 [propose-tachyon-state-orchestration 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.18.4 [propose-tachyon-state-orchestration 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.18.5 [propose-tachyon-state-orchestration 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.18.6 [propose-tachyon-state-orchestration 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.18.7 [propose-tachyon-state-orchestration 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.19 `qualify-additional-model-and-state-families`
- [ ] 5.19.1 [qualify-additional-model-and-state-families 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.19.2 [qualify-additional-model-and-state-families 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.19.3 [qualify-additional-model-and-state-families 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.19.4 [qualify-additional-model-and-state-families 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.19.5 [qualify-additional-model-and-state-families 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.19.6 [qualify-additional-model-and-state-families 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.19.7 [qualify-additional-model-and-state-families 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.20 `qualify-fusion-and-optimized-attention`
- [ ] 5.20.1 [qualify-fusion-and-optimized-attention 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.20.2 [qualify-fusion-and-optimized-attention 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.20.3 [qualify-fusion-and-optimized-attention 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.20.4 [qualify-fusion-and-optimized-attention 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.20.5 [qualify-fusion-and-optimized-attention 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.20.6 [qualify-fusion-and-optimized-attention 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.20.7 [qualify-fusion-and-optimized-attention 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.21 `qualify-real-checkpoint-performance`
- [ ] 5.21.1 [qualify-real-checkpoint-performance 8.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.21.2 [qualify-real-checkpoint-performance 8.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.21.3 [qualify-real-checkpoint-performance 8.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.21.4 [qualify-real-checkpoint-performance 8.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.21.5 [qualify-real-checkpoint-performance 8.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.21.6 [qualify-real-checkpoint-performance 8.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.21.7 [qualify-real-checkpoint-performance 8.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.22 `quantize-and-tier-kv-storage`
- [ ] 5.22.1 [quantize-and-tier-kv-storage 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.22.2 [quantize-and-tier-kv-storage 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.22.3 [quantize-and-tier-kv-storage 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.22.4 [quantize-and-tier-kv-storage 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.22.5 [quantize-and-tier-kv-storage 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.22.6 [quantize-and-tier-kv-storage 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.22.7 [quantize-and-tier-kv-storage 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.23 `reuse-compatible-prefixes-in-batches`
- [ ] 5.23.1 [reuse-compatible-prefixes-in-batches 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.23.2 [reuse-compatible-prefixes-in-batches 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.23.3 [reuse-compatible-prefixes-in-batches 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.23.4 [reuse-compatible-prefixes-in-batches 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.23.5 [reuse-compatible-prefixes-in-batches 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.23.6 [reuse-compatible-prefixes-in-batches 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.23.7 [reuse-compatible-prefixes-in-batches 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.24 `run-bounded-external-autotuning`
- [ ] 5.24.1 [run-bounded-external-autotuning 4.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.24.2 [run-bounded-external-autotuning 4.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.24.3 [run-bounded-external-autotuning 4.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.24.4 [run-bounded-external-autotuning 4.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.24.5 [run-bounded-external-autotuning 4.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.24.6 [run-bounded-external-autotuning 4.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.24.7 [run-bounded-external-autotuning 4.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.25 `select-kernels-from-measured-context`
- [ ] 5.25.1 [select-kernels-from-measured-context 5.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.25.2 [select-kernels-from-measured-context 5.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.25.3 [select-kernels-from-measured-context 5.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.25.4 [select-kernels-from-measured-context 5.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.25.5 [select-kernels-from-measured-context 5.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.25.6 [select-kernels-from-measured-context 5.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.25.7 [select-kernels-from-measured-context 5.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.26 `serve-continuous-batches-with-qos`
- [ ] 5.26.1 [serve-continuous-batches-with-qos 6.1] Run affected cargo fmt/check/clippy/tests and conformance in both relevant workspaces and affected extension repositories; keep baseline F32 tests passing.
- [ ] 5.26.2 [serve-continuous-batches-with-qos 6.2] Validate any changed WIT and old/new linking, OpenSpec deltas and native/wasm boundaries; test Linux, Windows/macOS and ARM where applicable, with explicit hardware skips.
- [ ] 5.26.3 [serve-continuous-batches-with-qos 6.3] Exercise cancellation, failure, memory pressure, invalid artifact/state reuse and tenant/session isolation; prove lease retirement waits for completion.
- [ ] 5.26.4 [serve-continuous-batches-with-qos 6.4] Execute versioned before/after real-checkpoint campaigns on appropriate real hardware using shared V0 evidence, recording tail latency, total memory, I/O, numeric and downstream quality. Do not mark skipped hardware passed.
- [ ] 5.26.5 [serve-continuous-batches-with-qos 6.5] Check third-party licenses, SBOM, signatures/provenance and artifact reproducibility where native libraries or generated artifacts change.
- [ ] 5.26.6 [serve-continuous-batches-with-qos 6.6] Verify targeted disable, safe fallback/Unsupported, pinned mode and generation rollback; document support limits, public architecture/API migration and measurements.
- [ ] 5.26.7 [serve-continuous-batches-with-qos 6.7] Update the roadmap coverage/support matrix with evidence and actual maturity only after implementation gates pass; archive only completed scope.

### 5.27 `verify-speculative-and-mtp-generation`
- [ ] 5.27.1 [verify-speculative-and-mtp-generation 5.3] Update the roadmap coverage index (E08 for stages 1-2, F03 and E09 for stage 3) only with qualified evidence.
