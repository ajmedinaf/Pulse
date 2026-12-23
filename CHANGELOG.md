# Changelog

## Unreleased

- `pulse studio`: local visual capacity planner with six company scenarios.
- `pulse plan`: cost, latency, VRAM and hosted-API comparison, with text, JSON, Markdown and HTML output and calibration from Pulse measurements.
- Split the command-line code into `src/cli`; command behavior is unchanged.

## 1.3.1

- Integración de 21 proveedores más.

## 1.3.0

- Promote the 1.3.0 CLI and report format without changing the benchmark engine.
- Build Windows and GNU/Linux x86-64 packages, test the exact ZIPs on separate runners, and publish checksums with the release.

## 1.3.0-rc.1

- Benchmark a running Ollama model with `pulse MODEL`; use the same options and engine as `bench`.
- List available models via the backend's read-only API with `pulse models`.
- Use `pulse simulate` for explicitly synthetic workloads. The old command remains a compatibility alias.
- Add a zero-argument start screen, backend-specific recovery hints, and a product-first quickstart.
- Keep existing benchmark defaults, report schemas, and experimental evidence.

## 1.2.1-rc.1

- Adds deterministic validation for individual runs and capacity summaries.
- Measures actual client adapter overlap separately from requested concurrency and the legacy scheduler peak.
- Rejects under-sized new capacity studies; retains historical observations with explicit eligibility limits.
- Withholds unsupported or indistinguishable capacity recommendations.
- Reports known integrity conflicts and checks open-loop arrival-to-completion in strict comparisons.
- Retains the Pulse executable and renames the local Cargo package to pulse-inference.

## 1.2.0

- Validates final request accounting and exposes scheduled-arrival, queue and dispatched latency separately.
- Adds reproducibility fingerprints and explicitly declared hardware/backend metadata without including secrets.
- Summarizes variability across repetitions, with opt-in seeded bootstrap only when sufficient independent evidence exists.
- Adds conservative plateau evidence and a capacity viewer with separate latency and rates.
- Captures live snapshot counts and TUI render cost during active runs.
- Verifies regression exit paths against a real loopback backend with a controlled delay.
- Publishes no automated releases. GPU validation and platform limits are documented separately.

## 1.1.0

- Capacity studies with latency and error objectives, request goodput, bounded repetitions and standalone evidence.
- Constant-rate or seeded Poisson arrivals, a bounded queue and explicit rejection and scheduler timing records.
- Versioned TOML study files and a CI-ready comparison gate with separate regression and inconclusive exits.
- Redesigned terminal overview, saved-study viewer, request timeline and autonomous HTML reports.
- Native Windows case study of Gemma 3 4B with short and long inputs.

## 1.0.0

- Closed-loop benchmark runner for OpenAI-compatible SSE and Ollama NDJSON.
- Loopback fixtures, CLI sweeps, prior-run comparison, portable reports and terminal dashboard.
- Explicit separation of content-event timing, backend usage and unavailable token timing.
