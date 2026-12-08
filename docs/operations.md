# Operating Pulse

## Closed-loop capacity

Run `pulse capacity --backend ollama --model gemma3:4b --levels 1,2,4,8 --repeat 2 --requests 12 --max-end-to-end-ms 4500 --max-first-content-ms 2400 --max-error-rate 0.01 --dir study`. Levels must be unique. At least one objective is required. `--budget` bounds measured and warm-up requests, and `--seconds` bounds the active experiment. Partial data is retained. The capacity report records per-run JSON alongside a summary JSON and a self-contained HTML chart gallery.

Latency objectives are individual upper bounds for successful requests; one observed violation makes the point fail. An error-rate ceiling and a throughput floor are run-level objectives. If a necessary metric is missing, the verdict is not evaluable. Compliance divides compliant requests by successful plus failed observations; cancellations and unstarted requests are not observations. Request goodput is successful requests meeting all configured per-request ceilings divided by measured seconds. If no per-request limit is set, goodput and compliance are absent rather than another name for throughput.

Choose the tested passing point with highest goodput, or successful throughput if goodput is not configured. Ties favor the lower concurrency. For repetitions the rate and p95 are medians of available run-level results; all repeats must pass. The two sweep directions alternate. The first failing point is ordered by concurrency, not time; no monotonicity assumption and no knee-point detector are used. A recommendation is not production capacity.

## Workload files

`pulse study --config examples/capacity-demo.toml --dir fixture-study --tui` reads schema 1. This subcommand takes experimental settings only from the file; the CLI supplies the output directory and view. Dataset paths are resolved relative to the file. TOML accepts a bearer environment variable name but not a token. Use `capacity` instead when changing settings directly on the command line. Unknown fields and mismatched versions are rejected.

- Interactive: short prompts, low concurrency and a first-content ceiling.
- Batch: longer prompts, higher concurrency and an end-to-end ceiling.
- Saturation: increase levels at fixed request settings and compare throughput with first-content and full response latency.
- Stress: use `bench --arrival-rate 30 --queue 32`; keep the destination local or use a server authorized for load testing.

## Open-loop semantics

`pulse bench --backend ollama --model gemma3:4b --requests 80 --concurrency 4 --arrival-rate 6 --queue 16 --output open.json` schedules arrivals on monotonic deadlines independently of completions. Add `--poisson-seed 42` for deterministic exponential inter-arrival gaps. Queue-full arrivals are recorded as rejections, not silently rescheduled. The timestamp at sender wake minus deadline is scheduling lag. Dispatch minus sender wake is client queue time. Service is HTTP dispatch to terminal event; their sum plus scheduling lag is arrival-to-completion. This client cannot measure the server's own queue directly. JSON contains the separate offer count, rejection observations and queued requests abandoned on stop. The existing `not_started` field includes rejections.

For open-loop regression objectives, latency ceilings include client waiting from scheduled arrival and the denominator includes queue rejections. Offsets in individual observations use the measurement's monotonic start. A cancelled run cannot pass a capacity or regression gate.

## CI regression gate

Use `pulse compare baseline.json candidate.json --fail-on-regression --same-environment` for measured runs. Inspect the results first and attest only when backend build, model digest, host, acceleration and measurement configuration are comparable. Pulse checks the recorded workload fingerprint, parameters, counts, offered schedule and provenance, and refuses an incompatible gate. Synthetic fixture ports are ignored. Descriptive comparison works across model/concurrency changes within the same provenance.

Adverse changes breach the gate if they exceed the larger of the relative and absolute tolerances. `--relative-percent`, `--latency-tolerance-ms`, `--rate-tolerance` and `--error-tolerance-points` configure those tolerances. To gate goodput, pass the same per-request SLO flags at comparison time. Native exit codes: 0 pass, 3 observed regression or candidate SLO failure, 4 non-comparable or missing evidence, 130 cancellation. The manual [regression fixture workflow](../.github/workflows/perf-smoke.yml) demonstrates the flow without a paid server. None of these thresholds claims statistical significance.

## Backend compatibility

| Backend | Status | Notes |
|---|---|---|
| Ollama native NDJSON | Verified | Real inference with Ollama 0.40.21; separate Windows Gemma case and Linux integration smoke. |
| llama.cpp Chat Completions | Verified | SSE tested on Linux build 13075 with a local model. |
| vLLM and LM Studio | Protocol-compatible, untested | Require compatible streaming Chat Completions and terminal `[DONE]`; disable `--include-usage` if unsupported. |
| Other endpoints | Partial / unsupported | Text output via these two protocols only; no provider-specific timestamp token guarantees or tool-call measurements. |

Use unique output paths, and restrict benchmarking to endpoints you own or are authorized to load. HTML reports are local files with inline assets and no Javascript requests.
