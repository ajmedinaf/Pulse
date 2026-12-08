# Benchmark methodology

## Closed loop

Pulse issues at most C concurrent requests. When a request settles, it replenishes the slot until N requests have started. Measured wall time starts before the first measured dispatch and stops after the last in-flight request settles. It excludes serial warm-up, report generation and terminal rendering.

A slower system causes this client to offer less load. It cannot characterize an independent arrival rate or correct coordinated omission. To look for saturation, sweep concurrency while keeping the workload and model fixed. Compare achieved requests/s with p95 and the error rate. A throughput plateau with higher latency is evidence consistent with saturation, not proof of its hardware cause.

## Reproducible protocol

1. Record model build, quantization, engine, server flags, hardware, process limits and cache settings separately. Pulse reports only values it knows.
2. Keep the client host and connection path fixed. Separate warm-cache and cold-cache runs. Do not mix fixture and measured endpoints.
3. For context-length effects run separate short and long JSONL files with equal request count, generation cap and temperature. Verify reported input usage when comparing lengths (UTF-8 bytes are not tokens).
4. Use repeats, alternate scenario order, and keep the individual reports. A single descriptive percentage is not statistical significance.
5. Check usage coverage and failures. A shorter failed or prematurely limited run is not an improvement. Save JSON per scenario and use CSV if you need to inspect individual requests.

HTTP proxies, transport buffering, prompt caches and process scheduling affect observations. Context windows, padding and token accounting are backend-specific. A seed is a parameter passed to the server, not a determinism guarantee.

The fixture implements a known initial delay, event gap and finite number of concurrent server slots so tests can create queueing without a model. Its timing outputs are client measurements **of the fixture**, not real LLM throughput. Its counters are made-up fixture units and are labeled synthetic in all exports.

## Independent offered load and repetitions

Open-loop runs retain rejected arrivals and scheduler lag. Compare dispatch-to-terminal service with arrival-to-terminal time before attributing delay to the server. With open-loop configured, timeout still measures individual dispatched request service; queue wait is reported separately.

Capacity repetitions alternate sweep direction. Point rates and P95 are run-level medians, not pooled request percentiles. Repeat statistics are computed per concurrency and metric over one value from each complete run with successful warm-up. The report retains the original per-run JSON so this can be audited. Sample standard deviation uses the N−1 denominator. Coefficient of variation is SD/mean and is omitted for non-positive means. Missing, non-finite, or incomplete observations cannot produce a confidence interval.

### Descriptive differences and statistical uncertainty

Default reports give descriptive statistics only. Back-to-back repetitions can share caches, background activity, thermal state, and drift. Alternating order is a control for deterministic order effects; it does not demonstrate independence.

If the experimental design supports independent repeats, use `capacity --assume-independent-repeats --bootstrap-seed 42` (or `assume_independent_repeats = true` and `bootstrap_seed = 42` in the TOML `[study]` section). With all planned observations present, at least eight valid repeats, and observed variation, Pulse reports a conditional 95% percentile bootstrap **interval for the mean**. It resamples N whole repeat summaries, with replacement, 4,096 times via SplitMix64 and unbiased index selection. Bounds are the nearest-rank 2.5th and 97.5th percentiles of the resampled means. The sorted inputs and stored bootstrap seed make the result reproducible on the same numeric platform. The minimum repeat count is a guardrail, not an assurance of nominal coverage, especially for small or skewed samples. Identical repeated values do not produce a zero-width interval.

Never resample correlated requests from one run to infer between-run uncertainty. Latency P95 summaries estimate variation of the **observed run-level P95**, not the uncertainty of a pooled tail quantile. Sparse per-run request counts make P95 and especially P99 coarse order statistics. Conditional intervals describe an estimate for one workload/level, not a statistically supported difference between workloads. Don't use interval overlap as a hypothesis test. For a difference claim, design a randomized or paired comparison in advance with enough independent blocks, test its run-level differences, and report effect size and uncertainty. Pulse's threshold gate is an operational rule, not a statistical test.

### Observed saturation

The optional plateau assessment is separate from the SLO recommendation. The default `--saturation-gain-percent 5` (TOML `saturation_gain_percent = 5.0`) means at most 5% throughput gain per doubling of offered concurrency. Pulse requires at least four levels with three fully observed repeats per level, positive nondecreasing median throughput, an earlier step whose observed gain exceeds the threshold even under the least favorable observed range, and two or more consecutive low-gain steps at the end of the tested sweep. For each adjacent concurrency pair `a < b`, the normalized gain is `exp(ln(rate_b / rate_a) / log2(b / a)) - 1`. The gain upper bound uses the next level's maximum divided by the previous level's minimum. The last level's lowest run p95 must also exceed the plateau start's highest run p95. These envelopes are measured extremes, **not confidence intervals**. A flat, noisy, nonmonotonic, incomplete, or undersampled study does not justify a boundary. This simple observed-plateau test is not a fitted knee algorithm and does not attribute the plateau to hardware.
