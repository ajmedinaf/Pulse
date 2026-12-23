# Architecture

One Cargo package. The library holds the measurement engine and the capacity planner; the executable supplies the CLI, TUI and studio. The runtime has no datastore or external dependency beyond the chosen inference endpoint.

| Module | Responsibility |
|---|---|
| `config`, `workload` | Validate numeric limits and endpoint policy; retain bounded JSONL prompts and describe the scenario. |
| `mock`, `protocol` | Host the loopback fixture; frame SSE and NDJSON incrementally without tying frames to HTTP chunks. |
| `adapter` | Reuse a Reqwest client, build protocol-specific requests, extract provider usage and classify failures. |
| `scheduler`, `engine` | Warm up separately, fill and replenish bounded in-flight slots, cancel and drain unfinished requests, publish snapshots. |
| `metrics` | Calculate nearest-rank percentiles and aggregate event-gap histograms, rates and coverage. |
| `report` | Versioned JSON, CSV, Markdown, HTML, and descriptive comparison of saved runs. |
| `planner` | Pure capacity model (demand, VRAM, throughput, queueing, cost), SVG charts and exports. No I/O. See [capacity planning](capacity-planning.md). |
| `cli` | Parse commands, one module per group; `studio` serves the planner on loopback; `terminal` draws the latest snapshot. |

The engine accepts a scenario and a workload and emits a `Run`. The TUI consumes a Tokio watch channel, not the HTTP stream; slow frames therefore do not backpressure request workers. Each worker owns its current histogram; successful histograms are merged as requests complete. Nonessential response text is discarded after parsing. The measurement clock is monotonic. The timestamp is written separately in UTC.

Additional adapters would extend request construction and event normalization. Keep the two currently supported protocols strict about terminal markers so a disconnected request cannot look successful.

## Independent arrivals

The optional clock feeds a bounded Tokio channel without awaiting capacity. Each offer either reaches the channel or gets a queue-full rejection record. The engine is the sole consumer; it dispatches only when a worker slot is free. Replenishment and scheduled arrival are separate control paths. On cancellation, it closes ingress and drains outstanding workers. The queue retains neither generated response text nor bearer credentials. The offsets are relative to the monotonic start and do not claim access to the server's own queue.

Capacity and regression consume saved measurements. The UI can open a capacity report without rerunning the benchmark.
