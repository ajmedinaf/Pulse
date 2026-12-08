# User guide

## Install and connect

Follow [Install](../README.md#install) and verify `pulse --version`.

The Linux x86-64 release targets GNU/Linux and is built and tested on the GitHub Actions Ubuntu runner. If the binary is incompatible with your distribution, build from source. Windows x86-64 and Linux x86-64 are the published packages; macOS is covered by CI, but the current release does not provide a macOS installer.

Pulse is a client. Start your inference server separately and make a model available there. For local Ollama, `pulse models` lists installed IDs and the byte sizes reported by Ollama. On a headless setup, start Ollama with `ollama serve` if no process is already listening, and verify with `ollama list`. Install missing weights explicitly in Ollama, if desired; Pulse never pulls them.

```sh
pulse gemma3:4b --output first.json
pulse gemma3:4b --tui
```

The positional form defaults to local Ollama, 20 measured requests, 4 workers maximum, 2 warm-ups, up to 64 output tokens per request and a 60-second timeout per request. A model identifier can be namespaced. Reserved command names take precedence: use `pulse bench --backend ollama --model models` to benchmark a model literally called `models`. Do not supply both a positional ID and `--model`.

### Other servers

Inference requires the full chat URL. Discovery uses a different, read-only URL:

```sh
pulse models --backend openai --endpoint http://127.0.0.1:8080/v1/models
pulse my-model --backend openai --endpoint http://127.0.0.1:8080/v1/chat/completions
```

If authentication is required, set the credential as an environment variable and pass its **name** with `--api-key-env`. Pulse accepts bearer auth only over HTTPS or loopback. A remote endpoint is contacted only when explicitly supplied. Check authorization, cost and rate limits first. Requests do not follow redirects or switch backends automatically.

## Configure a workload

Set `-n` / `--requests`, `-c` / `--concurrency`, `--warmup`, and `--max-tokens` for your experiment. Use one `--prompt` or a `--dataset`, not both. A dataset is JSONL: one object with a string field named `prompt` per line. See [examples/prompts.jsonl](../examples/prompts.jsonl). To model a steady independent arrival stream, set `--arrival-rate 4 --queue 16`; offers that encounter a full queue are recorded, not silently rescheduled. Use `--poisson-seed` for reproducible random spacing.

## Read the result

- **First HTTP content** is the time to the first non-empty streamed content observed by the client. HTTP events can aggregate tokens; this is not true model TTFT.
- **End-to-end latency** includes time to the terminal stream marker. Open-loop objectives also account for the wait from scheduled arrival.
- **Throughput** counts successful responses per measured second. **Goodput** counts only successful responses within configured per-request ceilings.
- **Observed client peak** is distinct from your concurrency target and does not measure work in parallel inside the model runtime.

See [Metrics](metrics.md) for coverage and backend differences.

## Find capacity and validate evidence

Run a capacity study with several levels and at least one objective:

```sh
pulse capacity --backend ollama --model gemma3:4b --levels 1,2 --requests 8 --repeat 2 --max-end-to-end-ms 4500 --dir study
pulse validate study/capacity.json
```

Adjust the example ceiling to your workload's needs. Increase sample size and independently repeat realistic workloads before using a recommendation in production. `validate` separates measurement integrity, evidence sufficiency and eligibility to recommend. A success exit means no integrity failure, not that every recommendation is supported. See [Experimental validity](experimental-validity.md) and [Operations](operations.md).

## Compare results and export reports

Run the same workload before and after the change. Keep model version, effective prompts, runtime and hardware comparable unless they are the variable being tested. Start with a descriptive `pulse compare before.json after.json`. Enable `--fail-on-regression --same-environment` only when you can attest equivalent measured conditions; a mismatch is inconclusive, not a pass. Saved runs can be rendered with `pulse report first.json --format html --output first.html`; use a new path or omit `--output` to write the report to stdout. Raw JSON can be exported directly using benchmark `--output`.

## Simulate without a model

```sh
pulse simulate --tui
pulse simulate -n 8 -c 2 --output synthetic.json
pulse report synthetic.json --format html --output synthetic.html
```

Simulation uses a controlled loopback fixture. It does not open a model or use a remote inference server. Compare synthetic runs only to synthetic runs. The TUI's Tab and arrow keys switch views, `x` cancels and `q` leaves.

## Troubleshooting

| Symptom | Next step |
|---|---|
| Cannot connect to Ollama | Check that it is listening on localhost:11434. Start it if stopped; use `pulse models` to check availability. |
| HTTP 404 | Check both the full chat URL and the exact model ID. If the ID is absent, install the model in the runtime first. |
| HTTP 401/403 | Verify the endpoint permissions and that the variable named with `--api-key-env` contains a valid key. |
| Requests time out | Verify the model is loaded, lower the concurrency, and allow time for a cold start using `--timeout-ms`. |
| A model file was rejected | Start a runtime with the weights and pass the server's model ID. Pulse does not load GGUF files. |
| TUI is not interactive | Use a real terminal and don't pipe the TUI; omit `--tui` for redirected output. |
| Output already exists | Choose a new filename; existing evidence is not overwritten. |

See the [CLI reference](cli.md) for precedence, commands and exit codes.
