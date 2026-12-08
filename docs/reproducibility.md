# Reproducibility and measurement integrity

Pulse keeps request wall-clock durations on monotonic client clocks. The UTC timestamp is a label, not a basis for a duration. Warm-up runs sequentially before the measured clock starts; failed warm-up is excluded from throughput and makes the regression gate inconclusive.

## Accounting invariants

- Planned = dispatched + not started. Dispatched = successful + failed + cancelled. Every dispatched ID is unique.
- Open-loop offered = dispatched + queue rejected + accepted but abandoned. Planned = offered + never offered. Rejected and dispatched IDs cannot overlap.
- Successful throughput divides successful completions by elapsed measurement time including queue drain; headline closed-loop SLO goodput divides compliant successes by that same time. Incomplete runs do not establish an operating recommendation.
- Dispatched service latency excludes client scheduling and queue delay. Open-loop arrival-to-completion starts at the **intended** arrival, not when a worker becomes available. The distribution is conditional on successful dispatched work; reject/abandon/never-offered counts must be read alongside it. This exposes common coordinated-omission effects but cannot assign plausible completion times to work that never ran. Closed-loop load still self-throttles.
- P50/P90/P95/P99 use nearest rank on success observations. With fewer than 20 samples P95 can be a maximum; with fewer than 100, P99 can be a maximum. HDR-based live metrics and event gaps are approximations; gaps measure content events, not true tokens. Usage-overflow totals become unavailable rather than wrapping. Raw observations are accessible in the JSON file used to generate a report.

## Context and fingerprint

Reports preserve schema 1 and read 1.1 reports with missing new fields. New reports include a separate method version and a FNV-1a 64-bit identifier of compact canonical JSON (recursively sorted keys, UTF-8, numeric encoding produced by serde_json). This is an experimental identifier, not a signature. Inputs include schema, method, version and build commit (when known), provenance, target OS/architecture, execution mode, backend/model, fixture or arrival configuration, workload hash, counts, generation settings and declared context. Timestamps, measured outcomes, endpoint URLs, prompts and credentials are not inputs. Raw reports do contain the configured endpoint: check it before sharing.

Client OS, architecture, console mode and build metadata are captured by Pulse. CPU, GPU, RAM, backend version, model revision, quantization and runtime are **operator declarations** via the optional environment variables PULSE_CPU, PULSE_GPU, PULSE_RAM, PULSE_BACKEND_VERSION, PULSE_MODEL_REVISION, PULSE_QUANTIZATION and PULSE_RUNTIME. Use non-sensitive labels; unknown values remain null. Package builds bind PULSE_BUILD_COMMIT to the audited 40-character source revision. A direct local build records the checked-out Git revision when discoverable; that revision doesn't establish that any local edits were included in it. A matching fingerprint is not proof of equal thermals, caching, network paths or contention. Deliberate A/B differences remain visible without silently treating them as zero.

## Rendering and repeat uncertainty

A live snapshot count includes warm-up phase, measurement notifications and final state. A TUI render counter uses monotonic time around draw/flush while a run remains active in the UI poll loop. It is not GPU/display time; it can include a frame while completion has happened but has not yet been consumed by the UI. Compare CLI/TUI only under the same workload.

Use independent study repetitions as the experimental unit; individual requests share a load, a queue and often caches. See [methodology](benchmark-methodology.md) for the documented bootstrap policy. A CI tolerance breach is operational evidence, not a significance test.
