# Local compute validation

**Engineering question:** How does verified discrete-GPU acceleration change the observed operating capacity of a local LLM inference server?

## Independent review of the historical evidence

Windows previously reported a Device Manager Code 31 on the Radeon RX 9070 XT and Vulkan only enumerated the integrated adapter. Ollama ran the CPU fallback. During the subsequent post-reboot study and this release-candidate preflight, Windows reported Code 0 and Vulkan enumerated the discrete card. The present study does not change drivers or the ordinary Ollama service. Code 31 does not establish a hardware defect or the root cause of a ROCm kernel error. See the [Microsoft Code 31 reference](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/cm-prob-failed-add) and [Ollama hardware support](https://docs.ollama.com/gpu).

The historical CPU/GPU comparison used two paired blocks (four isolated processes) and confirmed genuine CPU and discrete-GPU execution. Its reported throughput and latencies describe those workloads, but 12 of 24 runs did not exercise the nominal concurrency:

| Workload | Configured client concurrency | Planned / dispatched per session | Peak observed in each session | Interpretation |
|---|---:|---:|---:|---|
| Short | 1 | 6 / 6 | 1 | Target reached |
| Short | 4 | 6 / 6 | 4 | Target reached |
| Short | 8 | 6 / 6 | 6 | No evidence at concurrency 8 |
| Long | 1 | 3 / 3 | 1 | Target reached |
| Long | 4 | 3 / 3 | 3 | No evidence at concurrency 4 |
| Long | 8 | 3 / 3 | 3 | No evidence at concurrency 8 |

The historical long-workload recommendation at GPU concurrency 8 is **withdrawn**. Both nominal long points 4 and 8 filled only three client slots. The CPU/GPU differences remain descriptive at actual observed load, not a basis for a recommendation at nominal levels never reached. In addition, the old launcher supplied descending levels in the second block, but Pulse 1.2 sorts the first sweep ascending. Original UTC start times establish that **both** blocks ran 1, 4, 8. CPU/GPU order and short/long order did reverse. The audit preserves per-run source SHA-256, timestamps, request counts, actual peaks and usage counts. Historical source output was not edited.

The older [1.1 CPU capacity pilot](case-study.md) did **not** have the same request-count defect: all eight short runs completed and peaked at their respective configured levels; all six completed long runs did likewise. The second long concurrency-2 run cancelled its two dispatched requests, and second long concurrency 1 never began. With eight planned requests, concurrency 8 was only one dispatch wave; that is evidence of a reached peak, not sustained capacity. The genuine short pilot result remains: at concurrency 4, goodput was 1.27 req/s (16/16 within SLO); at 8, raw throughput rose to 1.32 req/s while goodput fell to 0.66 req/s (8/16).

Historical successful responses reported 38 input tokens for short prompts and 790 for long prompts. The repeated long prompts share a large common prefix. This can affect cache behavior and is why no causal context-length estimate is made.

## Corrected experimental design

The corrected design uses Ollama 0.40.21 and the same installed Gemma 3 4B Q4_K_M model, digest 68ceab7e468a31c988b44d5a4984a0e21f58c4f7158c6ce29c1804babac38df7, context 4,096 and two server slots. CPU-only and GPU conditions use fresh loopback server processes. In both, Vulkan is disabled; the GPU treatment is confirmed ROCm dispatch to the RX 9070 XT. GPU placement requires an identified ROCm device, all layers offloaded and full reported VRAM placement; CPU requires zero reported VRAM. Placement and Windows status are recorded before and after the benchmark. Those checks measure reported model placement, not total system VRAM or temperature.

- **Design:** two matched CPU/GPU pairs, concurrency 1/4/8 and 16 measured requests plus two warm-ups per point. Concurrency 8 has two request-equivalents per slot, not a claim that eight live requests were maintained throughout. Verify the observed client peak in every point and do not equate it with concurrent execution inside the model server, which is configured for two slots.
- **Order:** pair 1 uses CPU then GPU, short then long, and 1/4/8; pair 2 uses GPU then CPU, long then short, and 8/4/1. Single-level calls prevent internal reordering. No conditions run concurrently. We did not instrument temperatures or normalize the Windows power state; pairing offsets some order effects, not all host noise. Outputs, current device status, script settings, and binary hashes are retained.
- **Prompts:** a fixed unique topic label precedes each prompt to reduce shared prefixes. Workloads of different lengths use the same labels; longer prompts repeat a fixed engineering context. Within a workload each measured request has its own prompt. Warm-ups reuse the first two measured prompts, and an isolated process is reused for the points of one condition. Consequently this is **a warm mixed-cache protocol, not a cold-cache test**. CPU and GPU replay byte-identical inputs. Report the backend's observed token distributions, not estimates from characters.
- **Budget:** 20 s request timeout, 135 s ceiling per point and 780 s overall measurement budget, fixed before the corrected runs. Cancellation or missing placement marks the corresponding pair incomplete. Cap generation at 24 output tokens, temperature 0, seed 42. The separate packaged-1.2.0 pilot exercised c=8 in both conditions for both workloads. The long CPU point dispatched all 16 requests and settled with 4 successes and 12 deadline failures; GPU settled 16/16 within the SLO. This established that 16 requests were feasible within the wall cap while exposing CPU overload under the unchanged request deadline. The pilot is not part of the corrected aggregates. An earlier placement check rejected CPU fallback because the discrete device had been masked; that attempt supplied no GPU evidence.
- **SLO:** first content ≤2,400 ms and full response ≤4,500 ms, with a run error-rate ceiling of 1%. A timeout is a real failure against this SLO, not a lost observation; a time-budget cancellation is not a successful response. Success throughput and goodput use each point's measured wall time.
- **Interpretation:** compare within paired blocks and report their median and range, two independent blocks at most. Percentiles use successful requests only; at 16 successes P95 is the sample maximum, and fewer successes reduce the detail further. No confidence interval or significance claim is made. First content and observed transport-event gaps are not TTFT or inter-token latency. CPU and ROCm use different kernels, so the treatment is the two execution paths within one server version, not a universal hardware advantage.

## Corrected study results

Two matched pairs completed on pulse 1.2.1-rc.1. All 24 runs dispatched 16 measured requests and reached the configured client peak, confirmed by the RC coverage field and independently reconstructed from recorded dispatch and completion intervals. All four isolated processes passed placement checks before and after the benchmark. The Windows discrete device stayed at Code 0; ROCm offloaded 35/35 layers. CPU reported zero model VRAM. Full placement is not evidence that all operations ran on GPU.

| Workload | Client c | CPU / GPU successful req/s | CPU / GPU goodput req/s | CPU / GPU full p95 ms | CPU / GPU within SLO |
|---|---:|---:|---:|---:|---:|
| short | 1 | 0.72 / 4.92 | 0.72 / 4.92 | 1430 / 209 | 32/32 / 32/32 |
| short | 4 | 1.36 / 7.69 | 1.36 / 7.69 | 2986 / 526 | 32/32 / 32/32 |
| short | 8 | 1.27 / 7.96 | 0.32 / 7.96 | 6377 / 1013 | 8/32 / 32/32 |
| long | 1 | 0.45 / 3.27 | 0.35 / 3.27 | 3461 / 318 | 18/32 / 32/32 |
| long | 4 | 0.79 / 5.09 | 0.67 / 5.09 | 10296 / 803 | 24/32 / 32/32 |
| long | 8 | 0.62 / 4.46 | 0.14 / 4.46 | 13595 / 1869 | 4/32 / 32/32 |

Rates and p95 values are medians of the two session-level observations. The SLO column sums the request counts from both sessions. P95 concerns successful requests only and should not be read as a reliable tail estimate. Timeouts count as noncompliant and do not enter success percentiles.

The backend reported 36–37 short input tokens and 788–789 long input tokens across successful requests with usage. CPU timeouts: short 0, long 10. GPU timeouts: short 0, long 0.

**Operational decision.** Use the verified GPU path on this host for these workloads. The highest observed median GPU goodput was at c=8 (short) and c=4 (long). These three tested levels and two pairs do not locate the true saturation knee, distinguish small differences reliably, or establish a production-safe concurrency.

Order sensitivity is visible: CPU long c=8 measured 1.09 successful req/s with 0 timeouts after lower long-load points, versus 0.15 successful req/s with 10 timeouts when it ran first in the second block. Both exercised eight observed client slots. Earlier requests may warm the cache, and timed-out client work may persist briefly on the server; neither effect was instrumented. Do not equate the paired median to a fixed cold- or warm-cache rate.

The offline evidence bundle includes per-point HTML, raw observations, paired differences and an independent concurrency/accounting cross-check. It identifies the best observed point without ranking any configuration that did not actually reach its configured peak.

## Reproduction on Windows

Build Pulse or extract its Windows release artifact. Use the expected SHA-256 from the release manifest, not an unverified download, and keep other heavy work and the ordinary inference service idle during measurements. The harness checks the binary, Ollama version, the already installed model and GPU. No models are downloaded. Choose a new output directory.

    .\scripts\run-paired-study.ps1 -PulseExe .\target\release\pulse.exe -ExpectedPulseSha256 <sha256> -Output corrected-paired-study

Add the Pilot switch to run only concurrency 8 in a single CPU/GPU pair. The JSON and invariant CSV contain observed peaks, accounting, throughput, reported output-token rates, goodput, SLO counts, latency and usage coverage; point JSON retains raw observations and HTML. The paired summary excludes unverified placement and incomplete, underfilled, or failed-warm-up points. Each point report comes from an isolated invocation of the capacity command and cannot by itself rank the other concurrency levels; read the paired summary to compare levels. SHA256SUMS.txt indexes all evidence. For an interrupted study read status.json before using any partial results. The historical benchmark artifacts remain independent of this reproduction.
