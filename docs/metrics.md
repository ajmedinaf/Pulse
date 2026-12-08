# Metric definitions

All times measured on the client use a monotonic clock. For request i, let s_i be just before the POST is constructed, e_i be when the terminal protocol message is processed, and c_i,j be when the HTTP read containing the end of nonempty text event j was observed. Multiple events completed by one read receive the same arrival timestamp. Times are exported in milliseconds unless noted.

| Export field | Definition |
|---|---|
| `latency_ms` | Distribution of e_i − s_i for completed, successful requests. |
| `first_content_ms` | Distribution of c_i,1 − s_i, for successes with nonempty text. Whitespace counts as content; role, finish-only and usage-only frames do not. |
| `content_event_gap_ms` | Distribution pooled across successful requests of c_i,j − c_i,j−1. Samples are quantized to microseconds and stored in a two-significant-digit HDR histogram. Same-read events may have zero observed gap. |
| `ttft_ms`, `inter_token_ms`, `client_tpot_ms` | Null. These adapters do not expose timestamped token boundaries. The usual (t_last − t_first)/(N − 1) requires actual token times; substituting content events or request end would change the metric. |
| Reported token totals | Sum provider usage over successes that report the given field. Separate counts describe coverage; null indicates no provider records. No tokenizer estimate is made. |
| `server_decode_tokens_per_second` | Ollama only: sum(eval_count) / sum(eval_duration nanoseconds / 10⁹) over successes with both positive fields. This is an aggregate of server timings, not combined client wall-clock throughput. |
| `server_decode_ms_per_token` | sum(eval_duration / 10⁶) / sum(eval_count) over the same subset. Not client TPOT. |
| `fulfilled_requests_per_second` | Successful responses / measured wall seconds. |
| `settled_requests_per_second` | (Successes + non-cancellation failures) / measured wall seconds. |
| `successful_output_tokens_per_second` | Sum successful completion tokens / measured wall seconds. Null unless every successful request reports usage and at least one exists. Failed and cancelled requests can still consume server work, which is not included. |
| `error_rate` | Non-cancellation failures / (successes + non-cancellation failures). Null if denominator is zero. |

Exact percentiles sort x_1 ≤ … ≤ x_n and select x_ceil(p × n), for p ∈ {0.50, 0.90, 0.95, 0.99}. HDR quantiles are approximate because the buckets have finite precision. TUI latency percentiles use live histograms; final JSON uses exact nearest rank for latency and first content.

Warm-up counts are exposed separately and do not enter the measured distributions. HTTP non-2xx, timeout, transport failure, malformed event, truncation and resource exhaustion are classified distinctly. Streaming content received on failed requests can appear in the raw sample, but is excluded from successful distributions. P99 with a small sample can simply be the maximum: always read it alongside sample count.
