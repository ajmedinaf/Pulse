# Pulse self-benchmark on Windows

## Question

How much additional work does the terminal dashboard introduce when the request
generator and synthetic endpoint are held constant? Where does this combined
local setup start rejecting offered requests?

## Method

One release-mode Pulse 1.2.0 development build ran both the client and the
embedded synthetic HTTP fixture on the same Windows machine. Neither mode used
a model, a GPU, nor a remote endpoint. Both ran in a real 120×40 Windows ConPTY.
The CLI performed its ordinary run and exported JSON; the TUI drew the normal
Overview and received `q` only after the terminal announced completion. Both
used the same server behavior, warm-up, concurrency, output cap and arrival
schedule. Six fresh-process pairs alternate CLI → TUI and TUI → CLI; each run
offers 320 requests at 60 req/s, with eight client workers and fixture slots,
a 32-request queue, a 20 ms first-content delay, a 5 ms event gap, and four
simulated output tokens. Rates use Pulse's measurement window, not total
process lifetime. The median of the within-pair differences and their full
range are reported; this is a descriptive engineering comparison, not a
significance test.

Separate closed-loop points exercise concurrency 1, 8, 32, 64 and 128
with up to 128 fixture slots, one output event and a 4 ms first-content
delay. Concurrency 256 was not measured: the application rejects values above
128 before starting the fixture. A separate open-loop series offers 80, 320, 1,000 and 2,500 req/s for
about three seconds each, with 32 client workers, eight server slots and a
16-request queue. The two curves use different fixtures and cannot be compared
as if they were the same workload.

The stability run offers 2,400 requests at 60 req/s, about 40 seconds. An
intentional early TUI exit during an overloaded run checks cancellation,
accounting, and delivery of the ConPTY alternate-screen restore sequence. An
independent follow-up run checks fresh-process recovery.

## Instrumentation and scope

- Windows `GetProcessTimes` supplies kernel plus user CPU time, including
  startup, fixture and teardown. `QueryProcessCycleTime` supplies a supporting
  cycle count. Cycles are **not converted to milliseconds**. Short CPU times
  can be quantized; the process CPU percentage uses one logical core as 100%.
- `GetProcessMemoryInfo` supplies working set, kernel-recorded peak working set
  as of the sampling point, and commit bytes. `GetProcessHandleCount` supplies
  handle count. Sampling is approximately 10 Hz. Very late allocations after
  the final sample may be omitted. This is native process memory, not GPU VRAM.
- Process counters cover the **client and in-process fixture together**. Host
  terminal/conhost/Python harness costs are outside these counters, though
  those processes share the machine and contend for resources.
- Scheduler lag is measured from the intended arrival to admission attempt,
  including rejected arrivals. Queue and arrival-to-completion percentiles are
  reported only for dispatched work with a corresponding timestamp. Neither
  hides rejects: offered, rejected, abandoned, and completed counts are kept
  separately. Percentiles use nearest rank. Per-run p95 values are not
  independent observations within the run.
- Snapshot count comes from the generator. TUI render timings are client-side
  elapsed time around terminal draws, including writes to the pseudoterminal,
  not GPU time or a full measure of the user's console or display.

## Results

Windows 11 Pro (build 26300), AMD Ryzen 7 7800X3D, 16 logical processors.
Tested executable: `pulse 1.2.0`, SHA-256
`c4007d0011572ce3a025850c5bf8cc41a9c5c6321cab64142a572db42cd8e1ea`. This is the Windows 1.2.0 development build
used for the observations below, not a claim that the release package SHA
is identical.

### CLI vs TUI

The median in each mode and the median of matched differences can differ
because the pairs experience different background noise. Positive deltas
mean TUI minus CLI. A percentage is omitted when a paired baseline is zero.

| Metric | CLI median | TUI median | Paired median Δ | Paired median Δ% | Paired Δ range |
| --- | ---: | ---: | ---: | ---: | ---: |
| Successful req/s | 59.21 | 59.24 | -0.02 | -0.03% | [-0.10, 0.43] |
| Service p95 (ms) | 92.41 | 92.52 | 0.50 | 0.54% | [-0.27, 1.14] |
| Arrival-to-completion p95 (ms) | 101.81 | 100.98 | -0.52 | -0.52% | [-3.16, 2.17] |
| Scheduler lag p95 (ms) | 15.99 | 15.76 | -0.36 | -2.21% | [-0.69, 0.06] |
| Process CPU (ms) | 109.38 | 218.75 | 78.13 | N/A | [-31.25, 234.38] |
| Process cycles (million) | 1426.45 | 1392.13 | -8.76 | -0.35% | [-173.36, 414.37] |
| Peak working set (MiB) | 11.88 | 12.94 | 1.10 | 9.29% | [0.65, 1.36] |
| Generator snapshots/s | 11.57 | 11.49 | -0.09 | -0.75% | [-0.38, 0.19] |

Each paired run completed all 320 requests without errors or drops. Each
TUI run drew 57 frames. Median total draw time was 27.38 ms, or
0.48 ms per frame averaged within a run. At the fixed sub-saturation
offered rate, neither request rate nor latency shows a stable directional
change. Peak working set rose in all six pairs. CPU time varied substantially
and Windows recorded zero for one headless run; the cycle count also does not
show a stable direction, so the data does not establish a reliable CPU-time
premium.

### Concurrency and offered load

| Closed-loop workers | Succeeded | Successful req/s | Service p95 (ms) |
| ---: | ---: | ---: | ---: |
| 1 | 64 | 62.99 | 17.36 |
| 8 | 64 | 508.84 | 22.01 |
| 32 | 128 | 2070.69 | 17.90 |
| 64 | 256 | 4176.78 | 21.63 |
| 128 | 512 | 5785.20 | 26.69 |

The highest combined-fixture rate observed was 5785.20 req/s at 128 workers. Some
closed-loop points were shorter than two process sampling intervals, so their
memory snapshots do not support a memory scaling conclusion.

| Open-loop offered req/s | Success req/s | Rejected / offered | Scheduler lag p95 (ms) | Client queue p95 (ms) | Arrival-to-completion p95 (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 80 | 78.75 | 0 / 240 (0.0%) | 16.03 | 0.07 | 70.25 |
| 320 | 166.21 | 416 / 960 (43.3%) | 15.80 | 91.51 | 309.76 |
| 1000 | 167.37 | 2448 / 3000 (81.6%) | 16.63 | 94.03 | 323.89 |
| 2500 | 167.19 | 6956 / 7500 (92.7%) | 15.90 | 95.92 | 314.85 |

At 80 offered req/s the fixture kept up. At 320 and above, completion rates
plateaued around 166–167 req/s and the bounded queue rejected excess work.
Near-identical completion rates at 1,000 and 2,500 offered req/s therefore
do **not** mean equivalent handling of demand. These are brief, unrepeated
points, not an estimate of the exact onset of saturation.

### Stability and cancellation

- 2,400 successes in 40.06 s, with no error, rejection or cancellation.
  P95 scheduler lag was 16.15 ms. Process CPU was 640.63 ms in
  40.19 s (1.59% of one logical core).
- Across 368 process samples, the observed peak working set was
  12.62 MiB. Between the sample at 2.09 s (after startup) and the
  last at 40.16 s, working set changed from 11.15 to 12.62 MiB, commit
  from 4.10 to 5.50 MiB, and handles from 139 to 143.
  The raw timeline, not a no-leak claim, is the useful result here.
- The intentional TUI interruption returned 130, emitted the terminal
  restore sequence and saved the report. Of 147 offered arrivals, 16
  completed, 4 were cancelled in flight, 119 were rejected, and 8
  were abandoned before dispatch. The remaining 253 planned arrivals had not
  been offered. The following fresh process completed 30 of 30 requests.

### Microbenchmarks

Run `cargo bench --locked --bench framing` separately. The Criterion suite
covers SSE and NDJSON framing, seeded arrival schedule construction,
nearest-rank calculation and serialization. Framing includes parser setup
and fixed synthetic payloads; percentile measurement includes copying the
sample buffer. These microbenchmarks do not stress real sockets, exercise
complete stream decoding, report allocator activity, or establish whole-process
CPU cost. The paired experiment above measures live snapshots and real
terminal draws without claiming their isolated CPU use. No speculative
optimization is justified by this data.

## Reproduce

From the repository on Windows, build Pulse in release mode. Install the two
development-only harness dependencies in an isolated Python environment:

```powershell
cargo build --locked --release
python -m venv ..\.pulse-perf-venv
.\..\.pulse-perf-venv\Scripts\python.exe -m pip install pywinpty==3.1.2 pyte==0.8.2
.\scripts\run-self-benchmark.ps1 -Python .\..\.pulse-perf-venv\Scripts\python.exe -Output ..\pulse-self-reproduction
```

The output path must not exist. Use `-Quick` to validate the harness before
collecting the full run. Do not mix Quick or older versions into the paired
analysis. Preserve `metadata.json` (it pins the tested binary by SHA-256),
`summary.json`, the raw Pulse JSON, and the per-process sample timelines
(`*.process.json`). The reference evidence is packaged separately from source.

## Limitations and decision

This is a local synthetic end-to-end envelope, not Pulse's isolated maximum
client throughput and not an inference latency benchmark. The fixture sleeps
between events; Windows wake-up granularity affects these results. The
short stability window can identify gross growth only; it cannot establish
the absence of leaks. The timing runs were sequential in one Windows session,
not across machines or isolated cores. A small or inconsistent throughput
difference is not a reason to remove the TUI. Prefer headless mode for CI;
use the TUI for investigation and describe its measured cost for this session
instead of claiming that it is free.

## Recheck the packaged Windows release candidate

The figures above are the historical 1.2.0 development-build study. They
are not results from an executable extracted from the release ZIP. For the
release-candidate check, use a fresh extraction of the exact Windows ZIP,
verify the ZIP against the release checksum, then record the extracted
executable's SHA-256. Do not substitute `target/release/pulse.exe`, even if
its reported version matches.

Keep `package-provenance.json` (archive and executable hashes, executable
path inside the ZIP, reported version and harness hash), the harness
`summary.json` and the raw per-run and process-sampling JSON together. The
release evidence bundle's `evidence/self-benchmark-rc/` directory is the
source of truth for packaged-candidate numbers. Check that the executable
hash in `summary.json` matches `package-provenance.json`. Build or report
metadata alone is not proof of executable identity.

Run from the source checkout with the same optional harness environment
as above. Replace the first path with the actual Windows release ZIP:

```powershell
$zip = (Resolve-Path 'PATH-TO-WINDOWS-RELEASE.zip').Path
Get-FileHash -LiteralPath $zip -Algorithm SHA256
# Compare the ZIP hash against the release's checksum manifest before proceeding.
$clean = Join-Path $env:TEMP ('pulse-rc-check-' + [guid]::NewGuid())
Expand-Archive -LiteralPath $zip -DestinationPath $clean
$hits = @(Get-ChildItem -LiteralPath $clean -Recurse -File -Filter 'pulse.exe')
if ($hits.Count -ne 1) { throw 'Expected exactly one packaged executable' }
$exe = $hits[0].FullName
Get-FileHash -LiteralPath $exe -Algorithm SHA256
$harness = (Resolve-Path './scripts/run-self-benchmark.ps1').Path
$python = (Resolve-Path '../.pulse-perf-venv/Scripts/python.exe').Path
$out = Join-Path (Split-Path (Get-Location) -Parent) 'pulse-rc-self-reproduction'
Push-Location -LiteralPath $clean
try { & $harness -Pulse $exe -Python $python -Output $out }
finally { Pop-Location }
```

As in the historical study, compare matched mode pairs and their spread.
A fixed offered rate below saturation does not measure a maximum rate.
The generator and the synthetic fixture share one Pulse process; Windows
process counters do not isolate the generator, the server, or UI draw CPU.
