![Pulse: API or your own GPUs? Cost, latency and capacity planning for company LLMs](docs/media/banner.svg)

# Pulse

**What would it take to run an LLM for your company?** Pulse turns headcount and usage into cost, latency, concurrency, GPU memory and a clear recommendation: hosted API or your own GPUs.
Business users move sliders; engineers edit every assumption, export the plan, and replace estimates with real measurements from the built-in load tester.

[![CI](https://github.com/ajmedinaf/Pulse/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ajmedinaf/Pulse/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

![Pulse Studio recommending owned GPUs for a back-office workload, with both options compared side by side](docs/media/studio.png)

## Quick start

With Git and a current stable [Rust](https://rustup.rs) toolchain:

```sh
git clone https://github.com/ajmedinaf/Pulse.git
cd Pulse
cargo run --release -- studio
```

The studio opens in your browser at `http://127.0.0.1:4717`. It runs locally, needs no model, API key or account, and ships with six ready-made company scenarios. The first build takes a few minutes.

## Two ways in

**Business.** Pick a scenario, move four sliders, tick "data must stay on our servers" if it applies. Read the recommendation.

**Technical.** Open *Technical parameters*, or use the CLI:

```sh
cargo run --release -- plan --scenario code-assistant --set users=2000 --set quant=int4
cargo run --release -- plan --format markdown -o plan.md
cargo run --release -- plan --format html -o plan.html
```

`--format json` gives the full result for scripts. `--file company.json` loads your own situation, `--params` lists every parameter.

## What the figures show

Three million short classifications a day ([`back-office`](src/planner/presets.rs)). Each chart's title states its finding.

<p>
  <img src="docs/media/plan/cost.svg" width="49%" align="top" alt="Monthly cost by number of users: owning gets cheaper than the API past the break-even point">
  <img src="docs/media/plan/concurrency.svg" width="49%" align="top" alt="Requests in flight at peak and GPUs needed, by number of users">
</p>

For the 500-person internal assistant, this is where hardware bought for today stops meeting its latency objective:

<p>
  <img src="docs/media/plan/saturation.svg" width="49%" align="top" alt="Time to first word rises sharply when demand outgrows today's GPUs">
  <img src="docs/media/plan/vram.svg" width="49%" align="top" alt="GPU memory split between model weights, KV cache, runtime and headroom">
</p>

| Scenario | Recommendation | Why |
|---|---|---|
| Internal assistant, 500 employees | Hosted API | $11k against $146k over 24 months |
| Confidential document analysis | Own GPUs | Data cannot leave the company |
| Back-office automation | Own GPUs | $164k against $279k over 24 months |
| Company-wide rollout, 25,000 employees | Hosted API | $1.7M against $2.0M: close enough that operating risk decides |

All figures come from editable assumptions, not vendor quotes. Every formula, default and limitation is in the [capacity planning model](docs/capacity-planning.md).

## Measure, then plan

Pulse is also a native load tester for Ollama and OpenAI-compatible servers. It measures streaming latency, finds the concurrency that still meets your objectives, and gates regressions in CI.

```sh
pulse capacity --backend ollama --model MODEL_ID --levels 1,2,4,8 --requests 24 --repeat 2 --max-end-to-end-ms 4500 --dir study
pulse plan --calibrate study/capacity.json --set gpu=l4 --set model=llm-4b
pulse compare baseline.json candidate.json --fail-on-regression --same-environment
```

Try it without a model: `cargo run --release -- simulate --tui`.

![Pulse capacity TUI showing tested concurrency levels, goodput, and SLO verdicts](docs/media/pulse-capacity.webp)

*In our CPU pilot, 8 clients produced more raw req/s than 4 (1.32 vs 1.27) but only half the goodput (0.66 vs 1.27 within SLO). Pulse recommends c=4.* See also the [paired CPU/GPU study](docs/compute-validation.md).

The current [release binaries][release] (v1.3.1) include the load tester; `plan` and `studio` need a source build until the next release.

## Tested on a real model

On a GPU, the uncalibrated planner predicted up to [3.4 times the measured throughput](docs/gpu-test-rx9070xt.md).

Pulse measured Qwen2.5 1.5B on a 4-core CPU server with a ticket-classification load. Throughput stopped at 0.5 requests/s, and a steady 0.4 requests/s already pushed p95 first content to 28.8 s. A company sending 3 million tickets a day would need more than 170 such servers at peak. [Method, raw data and limits](docs/enterprise-test.md).

## Architecture

```
src/planner/   pure model: demand, hardware, latency, cost, recommendation, charts, exports
src/cli/       one module per command group, including the studio server
studio/        static page: collects inputs, places the server's numbers and charts
src/*.rs       measurement engine: scheduler, protocol adapters, metrics, validity, reports
```

The browser does no arithmetic, so the page, the CLI, the HTML report and the figures above cannot disagree. Details in [architecture](docs/architecture.md).

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Demo video

[Watch PULSE.mp4](https://cdn.jsdelivr.net/gh/ajmedinaf/Pulse@bc11c661cc4dc318136fe417213931ac518a8662/docs/media/PULSE.mp4)

## Supported Backends

| Backend | Status | Streaming protocol |
| --- | --- | --- |
| Ollama | Verified | NDJSON from `/api/chat` |
| llama.cpp | Verified | SSE from `/v1/chat/completions` |
| Other OpenAI-compatible endpoints | Protocol compatibility | Chat Completions SSE with a `[DONE]` marker |

Run `pulse providers` to list 21 hosted provider profiles. See the [provider guide](docs/providers.md).

For a custom OpenAI-compatible server, pass its model ID and full chat endpoint:

```sh
pulse MODEL_ID --backend openai --endpoint http://127.0.0.1:8080/v1/chat/completions
```

## Documentation

- **Plan capacity:** [Capacity planning model](docs/capacity-planning.md)
- **Use Pulse:** [User guide](docs/user-guide.md) · [CLI reference](docs/cli.md) · [Examples](docs/examples.md)
- **Understand the results:** [Metrics](docs/metrics.md) · [Benchmark methodology](docs/benchmark-methodology.md) · [Experimental validity](docs/experimental-validity.md)
- **Inspect the system:** [Architecture](docs/architecture.md) · [Performance](docs/performance.md) · [Reproducibility](docs/reproducibility.md)

## License

[MIT](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)

[release]: https://github.com/ajmedinaf/Pulse/releases/latest
