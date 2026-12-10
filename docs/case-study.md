# Case study: operational capacity of local Gemma 3 4B

**Question.** On this workstation, which tested client concurrency gives the best compliant throughput for an interactive workload?

**Hypothesis.** Increasing concurrency will initially help throughput, then push client-observed latency past the service budget. The maximum measured rate may not be the best operating point.

## Raw experiment data

| CPU pilot workload | Capacity JSON | Original HTML report | Per-run request observations |
| --- | --- | --- | --- |
| Short (complete) | [JSON](data/cpu-pilot-short/capacity.json) | [HTML](data/cpu-pilot-short/capacity.html) | [Run JSON files](data/cpu-pilot-short/) |
| Long (interrupted) | [JSON](data/cpu-pilot-long/capacity.json) | [HTML](data/cpu-pilot-long/capacity.html) | [Run JSON files](data/cpu-pilot-long/) |

The files are the original pilot exports. Download the HTML files and open them in a browser to view the rendered reports.

## Environment and protocol

- Windows 11 Pro x64 (build 26300); AMD Ryzen 7 7800X3D; 32 GB installed RAM.
- The system has a Radeon RX 9070 XT, but **the study used CPU only**. Ollama's process listing said `100% CPU`; runner logs identified the CPU backend. The regular service failed to initialize its ROCm kernel. An isolated local runner was used rather than changing the service or drivers. See the [hardware diagnosis](compute-validation.md) and [Ollama hardware support](https://docs.ollama.com/gpu).
- Ollama native API v0.40.21; `gemma3:4b`, digest prefix `68ceab7e468a`, Gemma 3 3.9B, Q4_K_M; loaded context 4,096. Parallel server slots configured to 2. Temperature 0, seed 42, generation bound 24, request timeout 20 s.
- Closed-loop client concurrency 1, 2, 4 and 8. Eight measured and two warm-up requests per point, two intended repeats, reversing the sweep for the second repeat. The short and long inputs were 146 and 4,482 UTF-8 bytes respectively; Ollama reported 38 and 790 input tokens per successful response.
- SLO: first content ≤ 2,400 ms and full response ≤ 4,500 ms for each successful request, and errors ≤ 1% at run level. The study has a 160 s wall budget per workload including warm-ups. Do not equate time to first content with TTFT. Point rates and P95s below are medians of their two run-level measurements.

## Short workload (complete)

| Client concurrency | Successful | Successful req/s | Full P95 ms | First content P95 ms | Goodput req/s | SLO compliant |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 16 | 0.70 | 1534 | 210 | 0.70 | 16/16 |
| 2 | 16 | 1.07 | 2189 | 385 | 1.07 | 16/16 |
| 4 | 16 | 1.27 | 3191 | 1774 | 1.27 | 16/16 |
| 8 | 16 | 1.32 | 6073 | 4728 | 0.66 | 8/16 |

![Measured throughput and goodput at four concurrency levels. Both peak differently; raw throughput rises slightly at eight while goodput falls.](media/case-short.svg)

**Decision:** choose **4** among these tested points under this SLO, not 8. Concurrency 8 had the highest raw throughput but half its observations missed a latency ceiling; the highest goodput was 1.27 compliant req/s at concurrency 4. This is a tested configuration, not the exact saturation knee or a production guarantee.

## Long workload (interrupted)

The long study stopped on its wall budget: **48 successes, two in-flight cancellations and 14 not dispatched** out of 64 planned. One whole sweep completed. The second sweep did not complete level 2 or reach level 1. Every completed point that could be evaluated missed a latency objective; no operating point is recommended. In the complete first sweep, even concurrency 1 missed the latency objectives. Do not compare medians that contain interrupted repetitions as if both runs completed.

## Limits and reproduction

Both context sets used a repeated base context with small scenario changes, so prompt caching can matter. No cache-reset or thermal isolation was performed. There are only eight measurements per run; P95 can be the maximum. OS activity was not pinned or isolated. No significance test, confidence interval, GPU speed claim or causal context-length estimate is made.

The short study's development executable still reported version 1.0.0; the long one reported 1.1.0 after the version bump. Both used the capacity implementation on this branch. Their exported artifacts retain the original versions. The bundled reproducibility evidence contains both native JSON point reports and original inputs.

To reproduce from the repository with an existing local Ollama server on Windows:

```powershell
cargo build --locked --release
.\scripts\run-gemma-study.ps1 -Model gemma3:4b -Output gemma-study
```

Check `processor.txt` before interpreting a run as CPU or GPU. The script does not install a model, reconfigure Ollama, or claim the same acceleration on another host.
