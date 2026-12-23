# Test with a real model and an enterprise arrival rate

**Question.** A large company sends 3 million support tickets a day to be classified (34.7 per second on average, the `back-office` scenario). What can Pulse tell them before they buy hardware?

**Short answer.** On a 4-core CPU server, this model is far too slow: more than 170 such machines would be needed at peak. This was measured on one machine, not at company scale, and says nothing direct about GPUs.

## Setup

- Model: Qwen2.5 1.5B Instruct, Q4_K_M (GGUF).
- Server: llama.cpp `llama-server`, 16 slots with continuous batching, prompt cache off.
- Machine: cloud VM, 4 vCPU Intel Xeon at 2.80 GHz, 15 GB RAM, no GPU.
- Workload: 2,000 synthetic tickets, about 300 input tokens each, answers capped at 20 tokens. The tickets are generated, not real company data.
- Objective: p95 first content within 3 s, errors at most 1%.

## 1. How much can one server do? (closed loop, 48 requests per level)

| Concurrency | Requests/s | p95 first content | Meets 3 s |
|---:|---:|---:|:---:|
| 1 | 0.50 | 2.4 s | yes |
| 2 | 0.51 | 4.1 s | no |
| 4 | 0.49 | 8.4 s | no |
| 8 | 0.49 | 16.5 s | no |
| 16 | 0.50 | 35.4 s | no |

Throughput does not grow with concurrency. Extra requests only wait.

This is one pass. Three repeats were planned and the run was stopped by a time limit after the first.

## 2. Steady traffic below that limit (0.4 requests/s, Poisson, 240 requests)

All 240 succeeded, but p95 first content was **28.8 s**, ten times the objective. A rate that looks safe (80% of measured throughput) is not. The cause of the gap with the closed-loop figure was not investigated.

## 3. The company's average rate (34.7 requests/s, 600 requests offered)

48 succeeded, 1 failed and 551 were never started: the load generator rejects arrivals once its 16 slots are busy. p95 first content was 37.0 s.

## What this means for the company

- At less than 0.4 requests/s per server, the average rate needs more than 87 of these servers and the 2x peak more than 174. The true number is higher, because 0.4/s already missed the objective.
- The planner's GPU answer for this scenario (19 x NVIDIA L4, $164k against $279k over 24 months) is an **estimate from a model of the hardware**. This test does not confirm it.
- Before buying, run the same commands on one GPU server and pass the result to the planner:

```bash
pulse capacity --endpoint http://YOUR-SERVER/v1/chat/completions --model YOUR-MODEL --dataset tickets.jsonl --max-tokens 20 --include-usage true --levels 1,8,32,64 --max-first-content-ms 3000 --max-error-rate 0.01 --seconds 900 --dir gpu-study
```

```bash
pulse plan --scenario back-office --set gpu=l4 --calibrate gpu-study/capacity.json
```

## Reproduce

Run `python make_tickets.py` in [data/enterprise-cpu](data/enterprise-cpu/), start the server, then use `pulse capacity` and `pulse bench --arrival-rate`. The raw results of each run are in the same directory.
