# Predicted against measured: RX 9070 XT

**Question:** how far is the planner's throughput estimate from a real card?

**Answer:** too high. 1.5 times the measurement with one request at a time, and 3.4 times with eight.

## Setup

- AMD Radeon RX 9070 XT 16 GB (ROCm), driver 32.0.31044.16, Windows.
- Ollama 0.40.25 serving `gemma3:4b` (Q4_K_M), all 35 layers on the GPU, 4,096 context per slot.
- Pulse 1.2.1-rc.1, closed loop, three prompts repeated, about 24 input and 59 output tokens per request, 3 repeats.
- `default`: the ordinary Ollama service, 20 requests per run. `parallel8`: a temporary server with `OLLAMA_NUM_PARALLEL=8`, 64 requests per run.

Every run is summarised in [runs.csv](data/gpu-rx9070xt/runs.csv). The raw run files are not in the repository.

## Measured (median requests per second)

| Concurrency | default | parallel8 |
|---:|---:|---:|
| 1 | 2.37 | 2.45 |
| 2 | 2.40 | 2.48 |
| 4 | 2.41 | 3.18 |
| 8 | 2.42 | 6.79 |

The ordinary service answered one request at a time, so extra clients only queued. With eight slots, throughput rose 2.8 times.
At concurrency 2 and 4 the first repeat was up to 55% faster than the other two. The cause is unknown.

## Predicted against measured

`gpu=rx9070xt model=llm-4b quant=int4`, same prompt and answer lengths.

| Concurrency | Predicted tokens/s | Measured | Measured / predicted |
|---:|---:|---:|---:|
| 1 | 198 | 134 | 0.68 |
| 8 | 1,342 | 394 | 0.29 |

The effect on capacity, for two cards and requests of this size:

| Plan | Users supported |
|---|---:|
| Uncalibrated, default engine limit of 256 parallel requests | 117,700 |
| Uncalibrated, `max_batch=8` | 23,900 |
| Calibrated from the 8-parallel run | 7,000 |

## Limits

One desktop card, one engine, one 4B model, very short requests, at most 8 in parallel. It does not show how a server GPU under an engine such as vLLM behaves, so the planner's constants are unchanged. Calibrate on the hardware you intend to buy.
