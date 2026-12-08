![Pulse - LLM Inference Performance Engine](docs/media/pulse-banner.svg)

# Pulse — LLM Inference Performance Engine

**Measure performance. Discover capacity. Prevent regressions.**

Pulse is a native Rust CLI for benchmarking LLM inference. Benchmark any model served by a supported Ollama or OpenAI-compatible streaming endpoint. Pulse sends requests to the server; it does not load or run models itself.

Use it to answer three questions: How long do responses take? How much traffic can this server handle within my latency budget? Did a change make performance worse?

https://github.com/user-attachments/assets/cccc2e9f-d8bf-4afc-b9fe-d4e5ab493836

## Install

Download the package for your OS from [Pulse 1.3.0-rc.1](https://github.com/ajmedinaf/Pulse/releases/tag/v1.3.0-rc.1). Compare the ZIP's SHA-256 with the release's `SHA256SUMS.txt` before extracting. The Linux x86-64 build targets GNU/Linux and is tested on the Ubuntu CI runner; build from source on other distributions if the binary is incompatible.

**Windows x86-64**, in PowerShell:

```powershell
Get-FileHash .\Pulse-1.3.0-rc.1-windows-x86_64.zip -Algorithm SHA256
Expand-Archive .\Pulse-1.3.0-rc.1-windows-x86_64.zip -DestinationPath pulse-windows
cd pulse-windows
.\pulse.exe --version
```

**Linux x86-64**:

```sh
sha256sum Pulse-1.3.0-rc.1-linux-x86_64.zip
unzip Pulse-1.3.0-rc.1-linux-x86_64.zip -d pulse-linux
cd pulse-linux
chmod +x pulse
./pulse --version
```

**From source**, with a stable Rust toolchain, Git and a native linker:

```sh
git clone --branch v1.3.0-rc.1 https://github.com/ajmedinaf/Pulse.git
cd Pulse
cargo install --locked --path .
pulse --version
```

Add the extracted executable's directory to `PATH` to use `pulse` from anywhere. Otherwise, use `.\pulse.exe` on Windows or `./pulse` on Linux in the examples below.

## Quickstart

With Pulse installed and Ollama running locally, list the model IDs available on your server:

```sh
pulse models
```

Replace `MODEL_ID` in the examples with the exact ID returned by your server. Pulse does not require a particular model or model family.

```sh
pulse MODEL_ID
pulse MODEL_ID --tui
```

The shorthand uses the local Ollama endpoint at `http://127.0.0.1:11434/api/chat`. It does not download a model, start a server, or fall back to a hosted API. For another server, see [Supported backends](#supported-backends).

No inference server? Try the controlled synthetic workload:

```sh
pulse simulate --tui
```

This uses an in-process loopback fixture. Its results are labeled synthetic rather than model performance. In the TUI, use Tab or the arrow keys to switch views, `x` to cancel and `q` to leave.

## What Pulse measures

- **Benchmark:** collect end-to-end latency, first HTTP content, successful requests per second, and token usage where the backend provides it.
- **Shape the load:** keep a fixed number of requests in flight (closed loop) or schedule arrivals independently with a bounded queue (open loop).
- **Discover capacity:** test several concurrency levels against service-level objectives (SLOs). Goodput counts only successful requests meeting the configured latency limits.
- **Check the evidence:** verify request accounting and actual client overlap before relying on recommendations; compare like-for-like runs to gate regressions in CI.
- **Inspect and share:** use the native terminal dashboard or export portable JSON, CSV, Markdown, and standalone HTML.

## Usage

```sh
# Save a benchmark, then vary load or input
pulse MODEL_ID --output baseline.json
pulse MODEL_ID -n 100 -c 8 --prompt "Explain how caching changes latency."
pulse MODEL_ID --dataset examples/prompts.jsonl -n 24 -c 4

# Test capacity at two concurrency levels against a latency ceiling
pulse capacity --backend ollama --model MODEL_ID --levels 1,2 --requests 8 --repeat 2 --max-end-to-end-ms 4500 --dir study

# Save another run under the same conditions, compare, then inspect and export
pulse MODEL_ID --output candidate.json
pulse compare baseline.json candidate.json
pulse validate baseline.json
pulse report baseline.json --format html --output baseline.html
```

The dataset example uses the JSONL file in the source checkout. Existing output files are not overwritten. Use `pulse --help` for operations and `pulse MODEL --help` for benchmark options. Scripts can continue using `pulse bench --backend ollama --model MODEL_ID`.

## Supported backends

| Backend | Status | Notes |
|---|---|---|
| Ollama native | Verified | NDJSON from `/api/chat`; `pulse models` queries `/api/tags`. |
| llama.cpp Chat Completions | Verified | Local SSE streaming, tested with a real model on Linux. |
| Other OpenAI-compatible servers | Protocol compatibility only | Require streaming text and the SSE `[DONE]` marker. Use an explicit endpoint; not every server supports usage events. |

For an OpenAI-compatible server, use the model ID it serves and its streaming Chat Completions URL:

```sh
pulse MODEL_ID --backend openai --endpoint http://127.0.0.1:8080/v1/chat/completions
```

Set `--include-usage false` if the server doesn't accept usage events. Only benchmark servers you are authorized to load. A GGUF path is not a server: load the weights in a runtime and use the served model ID. See the [user guide](docs/user-guide.md) for credentials and troubleshooting.

## Architecture

![Arrivals and request workers feed protocol adapters, metrics, and the dashboard and reports](docs/media/architecture.svg)

Tokio runs bounded workers; backend adapters turn SSE or NDJSON into observations. The analysis engine builds versioned results that the Ratatui dashboard and standalone reports consume. See [Architecture](docs/architecture.md).

## Example benchmark

The [paired CPU/GPU study](docs/compute-validation.md) used Gemma 3 4B Q4_K_M as one test model under fixed Ollama workloads. The short case shows the difference between response rate and compliant response rate; on the long GPU workload, raising concurrency from 4 to 8 reduced goodput from 5.09 to 4.46 req/s.

| Short workload, observed concurrency 8 | Successful req/s | Goodput req/s | Met both latency ceilings |
|---|---:|---:|---:|
| CPU | 1.27 | 0.32 | 8/32 |
| GPU | 7.96 | 7.96 | 32/32 |

Maximizing throughput is not the same objective as maximizing goodput. The study used 2,400 ms to first HTTP content and 4,500 ms to completion, with a 1% run error cap. These descriptive results cover one setup and two paired blocks, not a hardware-wide speedup or a sustained saturation limit. First HTTP content is not necessarily the first model token.

## Documentation

[CLI reference](docs/cli.md) · [User guide](docs/user-guide.md) · [Metrics](docs/metrics.md) · [Architecture](docs/architecture.md)

[Benchmark methodology](docs/benchmark-methodology.md) · [Experimental validity](docs/experimental-validity.md) · [Reproducibility](docs/reproducibility.md) · [Performance](docs/performance.md) · [Case studies](docs/case-study.md)

## License

[MIT](LICENSE). See [third-party notices](THIRD-PARTY-NOTICES.txt).
