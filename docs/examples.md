# Examples

## No install beyond Rust

```sh
cargo run --locked -- simulate --tui
cargo run --locked -- simulate --backend ollama --output ollama-fixture.json
cargo run --locked -- simulate --behavior mixed --requests 21 --warmup 0 --output mixed.json
```

The mixed fixture returns HTTP 429 on every sixth dispatched fixture call in a cycle of seven and ends every seventh without a terminal marker. Request-to-outcome assignment can vary with concurrent arrival order. The mixed command returns 2, but still writes its report.

## Use two workloads

Each nonblank line in a dataset must be a JSON object with a nonempty string `prompt`. Prompts cycle in file order as slots are assigned. Keep separate JSONL files if you want to compare context sizes without mixing their distributions.

```sh
pulse bench --backend ollama --model llama3.2 --dataset examples/prompts.jsonl --requests 40 --concurrency 2 --warmup 2 --max-tokens 64 --temperature 0 --seed 42 --timeout-ms 90000 --output run.json
pulse sweep --backend ollama --model llama3.2 --dataset examples/prompts.jsonl --requests 50 --levels 1,2,4,8 --dir results
pulse compare results/c1.json results/c8.json
```

## Compatible API and credentials

```sh
pulse doctor --backend openai --endpoint http://127.0.0.1:8080/v1/models
pulse bench --backend openai --endpoint http://127.0.0.1:8080/v1/chat/completions --model local --api-key-env LOCAL_MODEL_TOKEN
```

Omit `--api-key-env` if authentication is disabled. Choose a server-side model identifier. If the server does not accept `stream_options.include_usage`, use `--include-usage false`. Pulse requires the OpenAI SSE `[DONE]` marker, or Ollama's `done: true`, to treat the response as complete.

## Export or compare

```sh
pulse report run.json --format json --output portable.json
pulse report run.json --format csv --output run.csv
pulse report run.json --format markdown --output run.md
pulse report run.json --format html --output run.html
pulse bench --backend ollama --model llama3.2 --tui --baseline run.json
```

Don't reuse an output filename. The interactive run writes its last result on exit if `--output` was set.
