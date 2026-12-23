# CLI reference

```text
pulse <MODEL> [BENCHMARK OPTIONS]
pulse <COMMAND> [OPTIONS]
```

Run with no arguments for the start screen, `pulse --help` for the command list, and `pulse MODEL --help` or `pulse <COMMAND> --help` for the relevant flags. Place the model ID or command before its flags.

| Entry point | Purpose |
|---|---|
| `pulse MODEL` | Benchmark using local Ollama by default, with optional `--tui` and `--output`. |
| `pulse bench --model MODEL` | The explicit benchmark form. Defaults to a local OpenAI-compatible endpoint for backward compatibility. |
| `pulse models` | List models using GET only. Defaults to Ollama's `/api/tags`; `--backend openai` uses `/v1/models` on port 8080. |
| `pulse simulate` | Exercise a synthetic loopback backend without model weights. |
| `pulse doctor` | Describe the binary and terminal. With `--backend`, probe model-list HTTP status. |
| `pulse sweep` | Run sequential benchmark configurations at several concurrency levels. |
| `pulse capacity` | Compare tested levels against SLOs; save individual runs, a summary and charts. |
| `pulse study` | Run a versioned TOML capacity scenario. |
| `pulse view-capacity FILE` | Open a saved capacity study in the terminal. |
| `pulse compare A B` | Compare run JSON files; optionally gate regressions. |
| `pulse validate FILE` | Check evidence in benchmark or capacity JSON without rerunning. |
| `pulse report FILE` | Render run JSON as HTML (default), CSV, Markdown, or portable JSON. |

For capacity planning, `pulse plan` prints an estimate (`--scenario`, `--file`, `--set key=value`, `--calibrate`, `--format text|json|markdown|html`, `--figures DIR`, `--list`, `--params`) and `pulse studio` opens it in a browser (`--port`, `--no-open`). See [capacity planning](capacity-planning.md).

## Resolution and safety

Reserved subcommands and aliases take precedence over a positional model. Set a colliding model name with `bench --model`. The two model forms are mutually exclusive. Explicit `--backend` and `--endpoint` override defaults; neither URL shape nor model name guesses a backend. Benchmarks use `/api/chat` on `127.0.0.1:11434` for Ollama or `/v1/chat/completions` on `127.0.0.1:8080` for OpenAI-compatible servers. An explicit `--endpoint` must include the complete path, which differs between inference and discovery. HTTP(S) URLs cannot contain userinfo, a query or a fragment. No connecting, downloading, or simulating happens when invoked without arguments.

## Exit codes

| Code | Meaning |
|---:|---|
| 0 | Success (for a regression gate, pass). |
| 1 | Setup, invalid model-file target, run configuration, or I/O error. |
| 2 | Invalid CLI syntax; also failed/rejected benchmark requests or an integrity failure from `validate`. Read the output to distinguish them. |
| 3 | Regression or SLO gate failed. |
| 4 | Comparison is inconclusive. |
| 130 | Workload interrupted. |

A failed workload can still save JSON evidence if an output path was requested.
