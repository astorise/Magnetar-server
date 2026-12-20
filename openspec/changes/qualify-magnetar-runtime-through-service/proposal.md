# Proposal: Qualify the Magnetar Runtime through the service boundary

## Why
Magnetar OpenSpec changes can only be tested in isolation inside the Magnetar
repository: their modules (serving loop, routing, prefix reuse, constrained
generation, adapters, speculation) have no production caller there. This
repository owns the production caller (HTTP/SSE transport) for the Runtime, so
the integration and production-readiness tasks belong here. Findings flow back
to Magnetar as issues, not as transport code inside Runtime Core.

## What Changes
- Bump the `magnetar-runtime` pin to a Magnetar `main` commit and keep it
  current through Renovate.
- Add service-level conformance tests (concurrent requests, unauthorized model
  references) and track the open integration items below as tasks of this
  change, each linked to the Magnetar task it came from.
- No Runtime Core change and no new authority for Components: the service only
  uses the existing Runtime Inference API.

## Source tasks (Magnetar)
- `connect-production-cli-and-service` 2.1, 2.2, 2.3 (A05).
- `serve-continuous-batches-with-qos` 2.1, 4.1, 5.1 (E01, E05, E06): production wiring.
- `enforce-precompiled-output-constraints`: request surface for constraints.
- `multiplex-models-and-lora-adapters`: request surface for adapters.
- `verify-speculative-and-mtp-generation` 2.3: request surface for speculation.

The 183 qualification gates of 27 Magnetar changes (cargo/conformance runs, WIT
linking, cancellation and memory-pressure cases, real-checkpoint campaigns,
licenses/SBOM, disable and rollback checks, support-matrix updates) are moved
here as section 5 of `tasks.md`, unchecked. Magnetar marks them as moved; they
are carried by this repository and are not verified by moving them. Magnetar-side
implementation and reconciliation tasks stay in Magnetar.
