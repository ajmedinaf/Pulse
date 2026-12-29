# Capacity planning model

`pulse plan` and `pulse studio` answer one question: what would it cost, and how fast would it feel, to serve an LLM to a company, on owned GPUs or through a hosted API?

This page lists every formula and assumption. The code is in [`src/planner`](../src/planner), the hand-checked tests in [`tests/planner.rs`](../tests/planner.rs). `pulse plan` prints the same arithmetic with your numbers substituted.

**These are planning estimates, not benchmarks or quotes.** Hardware figures are approximate datasheet values, GPU prices and API tiers are illustrative. Replace them with your own (`pulse plan --params` lists every parameter), and replace assumed throughput with a measurement before buying.

## 1. Demand

```
requests/day  = users x active_share x requests_per_user_day
average req/s = requests/day / (active_hours x 3600)
peak req/s    = average req/s x peak_factor
tokens/month  = requests/day x days_per_month x tokens per request
```

Users in month `m` are `users x (1 + monthly_growth)^m`.

## 2. Memory

```
weights (GB)        = parameters (billions) x bytes per parameter      fp16 2, int8 1, int4 0.55
KV bytes per token  = 2 x layers x KV heads x head size x 2 bytes
KV per request (GB) = KV bytes per token x (input + output tokens) / 1e9
free VRAM           = GPUs x (VRAM x 0.9 - 1 GB) - weights
KV slots            = free VRAM / KV per request
```

A model copy (replica) uses the smallest of 1, 2, 4, 8 or 16 GPUs that leaves room for at least 4 requests.

| Size class | Parameters | Layers | KV heads | Head size |
|---|---:|---:|---:|---:|
| `llm-4b` | 4B | 34 | 4 | 256 |
| `llm-8b` | 8B | 32 | 8 | 128 |
| `llm-32b` | 32B | 64 | 8 | 128 |
| `llm-70b` | 70B | 80 | 8 | 128 |

## 3. Throughput

With continuous batching, one decode step reads the weights once for the whole batch `b`, reads each request's KV cache, and computes about `2 x parameters` operations per token:

```
bandwidth = GPU bandwidth x 0.7          (x GPUs x 0.85 when a copy spans several)
compute   = dense 16-bit TFLOPS x 0.5    (same scaling)
context   = input tokens + output tokens / 2
step(b)   = (weights + b x KV bytes per token x context) / bandwidth + b x 2 x parameters / compute
prefill tokens/s = compute / (2 x parameters)
```

The batch is the largest `b` within the KV slots and `max_batch` whose per-user speed `1 / step(b)` still meets `min_tokens_per_s`. Then:

```
decode tokens/s = b / step(b)
requests/s      = 1 / (output tokens / decode tokens/s + input tokens / prefill tokens/s)
```

## 4. Latency and sizing

```
serving copies  = ceil(peak req/s / requests/s / target_utilization)
queue wait      = rho^(sqrt(2(c+1)) - 1) / (c (1 - rho)) x service time     (Sakasegawa, M/M/c)
TTFT p95        = 0.05 s network + input / prefill + step(b) + 3 x queue wait
full answer     = TTFT p95 + (output tokens - 1) x step(b)
in flight       = peak req/s x full answer                                  (Little's law)
```

`c` is the number of serving copies, `rho` their utilization, service time `1 / requests/s`. Copies are added until TTFT p95 meets `max_ttft_s`. High availability adds one spare, not counted in latency. The factor 3 is `ln 20`, the p95 of an exponential wait.

## 5. Cost

```
hardware     = GPUs x GPU price x (1 + server_overhead)
own / month  = hardware / amortization_months
             + GPUs x watts / 1000 x 730 h x PUE x $/kWh
             + operations
API / month  = input tokens/1e6 x input price + output tokens/1e6 x output price
```

Operations defaults to $4,000 a month (roughly a third of an engineer). Set it to your own figure: at small scale it decides the answer. Hardware is assumed to arrive the month it is needed and is charged by amortization, so early exit from a purchase is not modeled.

`rx9070xt` (AMD RX 9070 XT, a desktop card) is there to measure on your own machine; `auto` never picks it.

With `gpu=auto`, Pulse picks the GPU with the lowest owned cost summed over the horizon.

| GPU | VRAM | Bandwidth | Dense 16-bit TFLOPS | Price | Power |
|---|---:|---:|---:|---:|---:|
| L4 | 24 GB | 300 GB/s | 120 | $2,800 | 72 W |
| L40S | 48 GB | 864 GB/s | 360 | $9,000 | 350 W |
| A100 | 80 GB | 2,000 GB/s | 310 | $16,000 | 400 W |
| H100 | 80 GB | 3,350 GB/s | 990 | $30,000 | 700 W |
| H200 | 141 GB | 4,800 GB/s | 990 | $36,000 | 700 W |

| API tier | $/M input | $/M output | First token | Tokens/s | Tokens/min limit | Assumed comparable to |
|---|---:|---:|---:|---:|---:|---|
| `small` | 0.15 | 0.60 | 0.4 s | 120 | 4M | 4B, 8B |
| `mid` | 1.00 | 4.00 | 0.6 s | 80 | 2M | 32B, 70B |
| `frontier` | 3.00 | 15.00 | 1.0 s | 60 | 1M | choose explicitly |

## 6. Recommendation

1. If data must stay in house, only owned hardware qualifies.
2. Otherwise owned hardware wins only if its horizon cost is more than 15% below the API, or the API misses the latency objectives.
3. Otherwise the API.
4. If nothing qualifies, Pulse says so and names the blocker.

The 15% margin stands for the operating risk of owning hardware. Break-even is the smallest user count at which a month of owned hardware costs no more than a month of API.

## Worked example

`pulse plan` with no arguments (500 users, 32B int8, A100):

| Step | Arithmetic | Result |
|---|---|---:|
| Peak load | 500 x 0.6 x 12 / (9 x 3600) x 3 | 0.333 req/s |
| Weights | 32 x 1 | 32 GB |
| KV per request | 262,144 B x 1,900 | 0.498 GB |
| KV slots | (80 x 0.9 - 1 - 32) / 0.498 | 78 |
| Step at batch 37 | (32e9 + 37 x 262,144 x 1,700) / 1.4e12 + 37 x 64e9 / 155e12 | 0.050 s |
| Prefill | 155e12 / 64e9 | 2,422 tokens/s |
| Capacity per copy | 1 / (400 / 741 + 1,500 / 2,422) | 0.863 req/s |
| Copies | ceil(0.333 / 0.863 / 0.7), raised to meet TTFT, plus a spare | 2 + 1 |
| Own per month | 3 x 16,000 x 1.35 / 36 + 184 + 4,000 | $5,984 |
| API per month | 118.8 x $1 + 31.68 x $4 | $246 |

## Calibrate with a measurement

Run `pulse capacity` on the hardware you would buy, with the model you would serve, then feed the study back:

```sh
pulse plan --calibrate study/capacity.json --set gpu=l4 --set model=llm-4b --set quant=int4
```

Measured output tokens/s, concurrency and p95 first-content time replace sections 3 and the prompt-reading part of section 4. Prompt and answer lengths in the plan should match the measured workload. `gpu` still supplies price and power.

An uncalibrated plan carries a warning, because in [our one GPU test](gpu-test-rx9070xt.md) the model predicted up to 3.4 times the measured throughput.

Calibrating also prints the throughput the model predicted beside the measured one. Calibrate from a single run file (such as `study/c4-r1.json`) so the prediction uses the measured prompt and answer lengths; a capacity study does not record them.

## Not modeled

Prompt caching, speculative decoding, disaggregated prefill, fine-tuning cost, rented cloud GPUs, mixed API and owned traffic, and the quality difference between models.
