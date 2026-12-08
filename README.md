![Pulse - LLM Inference Performance Engine](docs/media/pulse-banner.svg)

# Pulse — LLM Inference Performance Engine

**Measure performance. Discover capacity. Prevent regressions.**

Pulse is a native Rust load generator and terminal profiler for streaming LLM inference. Find the fastest operating point that still meets your latency budget; use the same tool to detect a regression before deploying a change.

![Real offline capacity viewer for a measured Gemma 3 4B CPU pilot](docs/media/pulse-capacity.webp)

## Quickstart

Download a Windows x86_64 or Linux x86_64 archive from the [release page](https://github.com/ajmedinaf/Pulse/releases/tag/v1.2.1-rc.1) and verify it against the release checksum manifest before extracting. Use the musl package on Linux if you need a standalone executable without a glibc dependency. No Rust toolchain is required to run the prebuilt packages.

Windows (PowerShell, from the extracted directory):

```powershell
.\pulse.exe --version
.\pulse.exe demo --tui
```

Linux (from the extracted directory):

```sh
chmod +x ./pulse
./pulse --version
./pulse demo --tui
```

From a local source checkout with stable Rust, or with the binary on PATH for the `pulse` commands:

```sh
cargo install --locked --path .
pulse demo --tui
pulse demo --output demo.json
pulse validate demo.json
pulse report demo.json --format html --output demo.html
pulse study --config examples/capacity-demo.toml --dir fixture-study --tui
```

The demo uses a **synthetic loopback fixture**. No model, network access or credentials are needed after installation. Use Tab or the arrow keys to change views, `x` to cancel and `q` to leave.

## What you can measure

| Need | Entry point |
|---|---|
| Benchmark an endpoint | `bench` for closed loop, or add `--arrival-rate` for scheduled open-loop traffic with a bounded queue |
| Find an operating point | `capacity` measures throughput, SLO compliance and goodput by concurrency |
| Gate regressions | `compare --fail-on-regression`: exit 0 pass, 3 regression, 4 inconclusive |
| Validate experimental evidence | `pulse validate run.json` distinguishes measurement integrity, evidence sufficiency and recommendation eligibility. |
| Reproduce and inspect | `study` reads versioned TOML; `report` renders portable evidence; `view-capacity` reopens a saved study |

## Corrected paired CPU/GPU pilot

Gemma 3 4B Q4_K_M on a Ryzen 7 7800X3D and Radeon RX 9070 XT. At the short workload's observed concurrency **8** (verified from request intervals; 32 requests per condition across two blocks):

| Condition | Successful req/s | Goodput req/s | Within latency SLO |
|---|---:|---:|---:|
| CPU | 1.27 | **0.32** | 8/32 |
| RX 9070 XT | 7.96 | **7.96** | 32/32 |

The limits were 2,400 ms to first content and 4,500 ms to completion, with a 1% run error cap. At c4 the corresponding goodput was 1.36 vs 7.69 req/s. For the long workload on GPU, c4 delivered 5.09 compliant req/s versus 4.46 at c8. These are descriptive results in one paired study, not a hardware-wide speedup or a sustained saturation limit.

Pulse distinguishes the configured level from observed client overlap. In the previous under-sized pilot, nominal long-workload c4 and c8 both peaked at 3; that recommendation was withdrawn, not retroactively estimated. See the [experiment audit, full results and reproduction](docs/compute-validation.md) and [validity rules](docs/experimental-validity.md).


```sh
pulse capacity --backend ollama --model gemma3:4b --levels 1,2,4,8 --repeat 2 --requests 8 --max-end-to-end-ms 4500 --max-first-content-ms 2400 --max-error-rate 0.01 --dir study
pulse compare baseline.json candidate.json --fail-on-regression --same-environment
pulse report run.json --format html --output run.html
```

## Pulse’s own overhead

The [self-benchmark](docs/performance.md) documents a paired CLI/TUI comparison, process CPU and memory measurements and a bounded soak. Its fixture runs in the same process, so results are for **client plus fixture**, not an isolated load-generator ceiling.

## Architecture

![Independent arrivals and bounded workers deliver timestamped observations to native TUI and reports](docs/media/architecture.svg)

Tokio drives bounded request workers. Backend adapters frame OpenAI-compatible SSE and Ollama NDJSON independently. Run-level analysis and persistent JSON are separate from the Ratatui consumer. The optional reports are standalone HTML, not another application.

## Installation and compatibility

Use a verified Windows or Linux x86_64 binary from the [release page](https://github.com/ajmedinaf/Pulse/releases/tag/v1.2.1-rc.1), or run `cargo install --locked --path .`. The latter builds from this checkout; `cargo install pulse` does **not** install this project. The Cargo name is already associated with [an unrelated library](https://docs.rs/pulse/latest/pulse/); the local Cargo package is pulse-inference, the executable remains pulse, and registry publishing is disabled.

| Supported protocol | Notes |
|---|---|
| OpenAI-compatible chat completions | SSE with terminal marker; output tokens/s requires complete usage coverage |
| Ollama chat | NDJSON with a terminal record and optional backend timings |

macOS native validation is pending. No remote service is required. See [operations](docs/operations.md), [metrics](docs/metrics.md), [reproducibility](docs/reproducibility.md), and [limitations](docs/benchmark-methodology.md). Content events do not establish true TTFT or inter-token timing. Small repeat counts produce descriptive results, not statistically supported differences.

## License

[MIT](LICENSE).
