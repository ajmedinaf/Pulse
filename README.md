![Pulse: LLM Inference Performance Engine](docs/media/pulse-banner.svg)

[![CI](https://github.com/ajmedinaf/Pulse/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ajmedinaf/Pulse/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-native-000000?logo=rust)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/ajmedinaf/Pulse?label=release)][release]

Pulse is a native Rust CLI that benchmarks streaming LLM inference against Ollama and OpenAI-compatible servers. It helps developers and infrastructure teams measure latency, find capacity under a service-level objective (SLO), and catch regressions before release.

## Quick start

Download a ZIP from the [latest release][release] and extract it, or use one of the commands below for v1.3.1. The built-in simulation opens the terminal dashboard without a model or server.

**Linux x86-64 (GNU)**

```sh
curl -fLO https://github.com/ajmedinaf/Pulse/releases/download/v1.3.1/Pulse-1.3.1-linux-x86_64.zip
unzip Pulse-1.3.1-linux-x86_64.zip -d pulse-1.3.1
chmod +x pulse-1.3.1/pulse
./pulse-1.3.1/pulse simulate --tui
```

**Windows x86-64 (PowerShell)**

```powershell
Invoke-WebRequest -Uri https://github.com/ajmedinaf/Pulse/releases/download/v1.3.1/Pulse-1.3.1-windows-x86_64.zip -OutFile Pulse-1.3.1-windows-x86_64.zip
Expand-Archive -Path Pulse-1.3.1-windows-x86_64.zip -DestinationPath pulse-1.3.1
.\pulse-1.3.1\pulse.exe simulate --tui
```

![Pulse capacity TUI showing tested concurrency levels, goodput, and SLO verdicts](docs/media/pulse-capacity.webp)

*In our CPU pilot, 8 clients produced more raw req/s than 4 (1.32 vs 1.27) but only half the goodput (0.66 vs 1.27 within SLO). Pulse recommends c=4.*

## Why Pulse?

- **Catch slow responses.** Measure end-to-end latency and time to first streamed content, a client-side signal distinct from model TTFT.
- **Find useful capacity.** Compare throughput with goodput: successful requests per second that also meet the latency limits.
- **Model different traffic patterns.** Hold concurrency steady with closed-loop load, or schedule independent arrivals with a bounded queue in open-loop mode.
- **Gate regressions in CI.** Compare saved baselines and fail a build when a comparable candidate breaches configured thresholds.
- **See and share results.** Inspect live runs in the native TUI and export standalone HTML, Markdown, CSV, or JSON.

## Demo video

[Watch PULSE.mp4](https://cdn.jsdelivr.net/gh/ajmedinaf/Pulse@bc11c661cc4dc318136fe417213931ac518a8662/docs/media/PULSE.mp4)

## Benchmark a real model

With Ollama running, list its models, then replace `MODEL_ID` with the exact ID returned by your server:

```sh
pulse models
pulse MODEL_ID --tui
```

## Install

Download the [release package][release] and extract the ZIP for your platform.

| Platform | From the extracted directory |
| --- | --- |
| Windows x86-64 | In PowerShell, run `.\pulse.exe --version`. |
| Linux x86-64 (GNU) | Run `chmod +x ./pulse`, then `./pulse --version`. |

Add that directory to `PATH` to use `pulse` as shown below. See the [install and connection guide](docs/user-guide.md#install-and-connect) for platform and server setup.

<details>
<summary>Verify the download</summary>

Download `SHA256SUMS.txt` from the same release. Compare the hash of your ZIP with the corresponding entry before extracting it. Replace `ARCHIVE.zip` with the downloaded filename.

- Windows (PowerShell): `Get-FileHash .\ARCHIVE.zip -Algorithm SHA256`
- Linux: `sha256sum ARCHIVE.zip`

</details>

<details>
<summary>Build from source</summary>

With stable Rust, Git, and a native linker:

```sh
git clone https://github.com/ajmedinaf/Pulse.git
cd Pulse
cargo install --locked --path .
pulse --version
```

To build an exact release, check out its tag before running `cargo install`.

</details>

## Usage & CI Workflow

### 1. Benchmark and save a baseline

```sh
pulse MODEL_ID -n 100 -c 4 --output baseline.json
```

### 2. Compare capacity under a latency objective

Test several concurrency levels, then validate the saved study. Replace the example latency ceiling with your own.

```sh
pulse capacity --backend ollama --model MODEL_ID --levels 1,2,4,8 --requests 24 --repeat 2 --max-end-to-end-ms 4500 --dir study
pulse validate study/capacity.json
```

### 3. Gate a candidate in CI and export a report

Rerun the same workload after your change. Use `--same-environment` only when the benchmark conditions are equivalent. The gate exits **3** for a regression and **4** when the comparison is inconclusive.

```sh
pulse MODEL_ID -n 100 -c 4 --output candidate.json
pulse report candidate.json --format html --output candidate.html
pulse compare baseline.json candidate.json --fail-on-regression --same-environment
```

**What `pulse compare` prints.** Excerpt from two runs of the built-in synthetic fixture, not model performance:

```text
SYNTHETIC FIXTURE  |  A: Openai/pulse-demo c2  →  B: Openai/pulse-demo c2
Metric                                  A            B         Δ %
Latency p95 (ms)                   478.99       488.98        2.09
First content p95 (ms)              91.85        91.39       -0.50
Content event gap p95 (ms)          45.05        45.31        0.57
Successful req/s                     4.32         4.31       -0.26
Successful output tokens/s          51.88        51.74       -0.26
Error rate (%)                       0.00         0.00         n/a
Note: Descriptive comparison only; no statistical significance claimed.
Evidence A: measurement PASS, adequacy WARNING.
Load A: configured 2, observed client peak 2.
```

See the [regression gate example](.github/workflows/perf-smoke.yml) and [CLI reference](docs/cli.md) for automation and exit codes.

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

## Real-World Example

[Paired CPU/GPU study](docs/compute-validation.md) · Gemma 3 4B Q4_K_M · short prompts · 8 concurrent clients. Latency ceilings: 2.4 s to first HTTP content and 4.5 s to completion.

| Device | Throughput (req/s) | Goodput (req/s) | Met both latency limits |
| --- | ---: | ---: | ---: |
| CPU | 1.27 | 0.32 | 8/32 |
| GPU | 7.96 | 7.96 | 32/32 |

Throughput counts all successful responses; goodput shows how many per second were fast enough to use.

## Engineering Highlights & Architecture

![Pulse architecture: arrivals and bounded request workers feed protocol adapters, metrics, and the dashboard and reports](docs/media/architecture.svg)

- **Native Rust, reusable engine.** One Cargo package separates the measurement library from the CLI and terminal presentation.
- **Bounded concurrency in Tokio.** The scheduler separates arrivals from worker dispatch, records queue-full rejections, and drains in-flight work on cancellation.
- **Incremental streaming adapters.** SSE and NDJSON framing handles arbitrary HTTP chunk boundaries and checks stream completion.
- **Decoupled Ratatui dashboard.** The renderer reads snapshots via a Tokio watch channel, without backpressuring request workers.
- **Versioned evidence and conservative validation.** Saved runs preserve request observations; validation separates measurement integrity, sample adequacy, and whether the tested points support a recommendation.

## Documentation

- **Use Pulse:** [User guide](docs/user-guide.md) · [CLI reference](docs/cli.md) · [Examples](docs/examples.md)
- **Understand the results:** [Metrics](docs/metrics.md) · [Benchmark methodology](docs/benchmark-methodology.md) · [Experimental validity](docs/experimental-validity.md)
- **Inspect the system:** [Architecture](docs/architecture.md) · [Performance](docs/performance.md) · [Reproducibility](docs/reproducibility.md)

## License

[MIT](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)

[release]: https://github.com/ajmedinaf/Pulse/releases/latest
