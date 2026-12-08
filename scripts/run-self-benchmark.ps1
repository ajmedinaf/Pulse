<#
.SYNOPSIS
Exercises Pulse's in-process synthetic fixture on Windows and records process-level costs.
.DESCRIPTION
Optional development harness; Pulse itself does not require Python. Install the pinned
harness packages in an isolated Python environment: pywinpty==3.1.2 and pyte==0.8.2.
Output must not exist. Quiet other workloads before running. Allow roughly 2 minutes.
#>
[CmdletBinding()]
param(
    [string] $Pulse = (Join-Path $PSScriptRoot '../target/release/pulse.exe'),
    [Parameter(Mandatory)] [string] $Output,
    [string] $Python = 'python',
    [switch] $Quick
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'This harness requires Windows ConPTY and process counters.' }
$binary = (Resolve-Path -LiteralPath $Pulse).Path
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
if (Test-Path -LiteralPath $out) { throw "Output already exists: $out" }
$mode = if ($Quick) { 'quick' } else { 'full' }
@'
import ctypes as C
from ctypes import wintypes as W
from collections import deque
from hashlib import sha256
import json
from pathlib import Path
import math
import os
import re
import platform
import statistics
import subprocess
import sys
import threading
import time

import pyte
from winpty import Backend, PtyProcess

kernel = C.WinDLL("kernel32", use_last_error=True)
psapi = C.WinDLL("psapi", use_last_error=True)

class Memory(C.Structure):
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD)] + [
        (field, C.c_size_t) for field in (
            "peak_working_set", "working_set", "peak_paged_pool", "paged_pool",
            "peak_nonpaged_pool", "nonpaged_pool", "commit_bytes", "peak_commit_bytes",
        )
    ]

kernel.OpenProcess.argtypes = [W.DWORD, W.BOOL, W.DWORD]
kernel.OpenProcess.restype = W.HANDLE
kernel.CloseHandle.argtypes = [W.HANDLE]
kernel.CloseHandle.restype = W.BOOL
kernel.GetProcessTimes.argtypes = [W.HANDLE] + [C.POINTER(W.FILETIME)] * 4
kernel.GetProcessTimes.restype = W.BOOL
kernel.QueryProcessCycleTime.argtypes = [W.HANDLE, C.POINTER(C.c_ulonglong)]
kernel.QueryProcessCycleTime.restype = W.BOOL
kernel.GetProcessHandleCount.argtypes = [W.HANDLE, C.POINTER(W.DWORD)]
kernel.GetProcessHandleCount.restype = W.BOOL
psapi.GetProcessMemoryInfo.argtypes = [W.HANDLE, C.POINTER(Memory), W.DWORD]
psapi.GetProcessMemoryInfo.restype = W.BOOL

def require(result):
    if not result:
        raise C.WinError(C.get_last_error())
    return result

def cpu_ms(handle):
    times = [W.FILETIME() for _ in range(4)]
    require(kernel.GetProcessTimes(handle, *(C.byref(t) for t in times)))
    return sum((t.dwHighDateTime << 32) + t.dwLowDateTime for t in times[2:]) / 10_000

def cycles(handle):
    counter = C.c_ulonglong()
    require(kernel.QueryProcessCycleTime(handle, C.byref(counter)))
    return counter.value

def handles(handle):
    count = W.DWORD()
    require(kernel.GetProcessHandleCount(handle, C.byref(count)))
    return count.value

def memory(handle):
    m = Memory()
    m.cb = C.sizeof(m)
    require(psapi.GetProcessMemoryInfo(handle, C.byref(m), m.cb))
    return m.working_set, m.peak_working_set, m.commit_bytes

def p95(values):
    if not values:
        return None
    return sorted(values)[math.ceil(len(values) * 0.95) - 1]

exe, output = (Path(arg) for arg in sys.argv[1:3])
quick = sys.argv[3] == "quick"
version = subprocess.check_output([str(exe), "--version"], text=True).strip()
output.mkdir(parents=True, exist_ok=False)
os.environ["PYWINPTY_BACKEND"] = str(Backend.ConPTY)
os.environ["PYWINPTY_BLOCK"] = "1"
common = dict(os.environ)
common["TERM"] = "xterm-256color"
common.pop("NO_COLOR", None)
common.pop("RUST_LOG", None)
metadata = {
    "schema": 1, "pulse_version": version, "binary_sha256": sha256(exe.read_bytes()).hexdigest(),
    "system": platform.platform(), "architecture": platform.machine(),
    "logical_processors": os.cpu_count(), "fixture": "embedded loopback HTTP fixture (no model)",
    "both_modes_terminal": {"backend": "ConPTY", "cols": 120, "rows": 40},
    "mode": "quick" if quick else "full",
}
(output / "metadata.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
rows = []

def run(name, options, mode="cli", cancel=False, timeout=90):
    target = output / (name + ".json")
    args = ["demo", *options, "--output", str(target)]
    if mode == "tui":
        args += ["--tui"]
    start = time.monotonic()
    child = PtyProcess.spawn([str(exe), *args], env=common, dimensions=(40, 120), backend=Backend.ConPTY)
    # PROCESS_QUERY_INFORMATION | PROCESS_VM_READ
    handle = require(kernel.OpenProcess(0x410, False, child.pid))
    transcript = deque(maxlen=32)
    screen = pyte.Screen(120, 40)
    stream = pyte.Stream(screen)
    lock = threading.Lock()
    stopped, restored, measuring = (threading.Event() for i in range(3))
    def reader():
        try:
            while chunk := child.read(8192):
                with lock:
                    transcript.append(chunk)
                    if mode == "tui":
                        stream.feed(chunk)
                        visible = "\n".join(screen.display)
                        if "Measuring" in visible:
                            measuring.set()
                        if re.search(r"\b(?:Complete|Cancelled)\s+\d+/\d+ settled\b", visible):
                            # "Completed" is a persistent KPI; only the phase line has a space after the whole word.
                            stopped.set()
                        if "\x1b[?1049l" in "".join(list(transcript)[-2:]):
                            restored.set()
        except (EOFError, OSError):
            pass
    pump = threading.Thread(target=reader, daemon=True)
    pump.start()
    samples = []
    quit_sent = False
    next_sample = start
    try:
        while child.isalive():
            now = time.monotonic()
            if now > start + timeout:
                raise TimeoutError(name)
            if now >= next_sample:
                try:
                    rss, peak, commit = memory(handle)
                    samples.append({
                        "elapsed_ms": round((now - start) * 1000, 3),
                        "working_set_bytes": rss, "peak_working_set_bytes": peak,
                        "commit_bytes": commit, "cpu_ms": cpu_ms(handle), "handles": handles(handle),
                    })
                except OSError:
                    if child.isalive():
                        raise
                next_sample = now + 0.1
            if mode == "tui" and not quit_sent and (stopped.is_set() or cancel and measuring.is_set() and now > start + 1):
                child.write("q")
                quit_sent = True
            time.sleep(0.015)
        elapsed = time.monotonic() - start
        total_cpu = cpu_ms(handle)
        total_cycles = cycles(handle)
        pump.join(timeout=1)
        status = child.exitstatus
        if status not in (0, 2, 130):
            with lock:
                tail = "".join(transcript)[-500:]
            raise RuntimeError(f"{name}: exited with {child.exitstatus}: {tail}")
        if mode == "tui" and not restored.is_set():
            raise RuntimeError(f"{name}: alternate screen restore sequence not observed")
    finally:
        kernel.CloseHandle(handle)
        child.close(force=True)

    result = json.loads(target.read_text(encoding="utf-8"))
    metrics = result["metrics"]
    arrivals = result.get("open_loop", {})
    lags = [
        row["timing"]["scheduler_lag_ms"]
        for row in result["requests"]
        if row.get("timing") and row["timing"].get("scheduler_lag_ms") is not None
    ] + [reject["scheduler_lag_ms"] for reject in arrivals.get("rejected", [])]
    expected = 130 if cancel else 2 if result["failed"] or arrivals.get("rejected") else 0
    assert status == expected, (name, status, expected)
    assert result["interrupted"] == cancel
    assert result["started"] == result["succeeded"] + result["failed"] + result["cancelled"]
    assert result["scenario"]["requests"] == result["started"] + result["not_started"]
    if arrivals:
        assert arrivals["offered"] == result["started"] + len(arrivals["rejected"]) + arrivals["abandoned_before_dispatch"]
    # Windows provides the process lifetime's peak working set as of each sample.
    # Last-export allocations after the final sample may not be reflected.
    peak = max((s["peak_working_set_bytes"] for s in samples), default=None)
    timing = [r["timing"] for r in result["requests"] if r.get("timing")]
    snapshots = result.get("live_snapshots")
    elapsed_ms = result["elapsed_ms"]
    row = {
        "name": name, "mode": mode, "exit_code": status, "arguments": ["demo", *options] + (["--tui"] if mode == "tui" else []),
        "wall_seconds": elapsed, "measurement_ms": result["elapsed_ms"],
        "success_req_s": metrics["fulfilled_requests_per_second"],
        "p95_request_ms": (metrics.get("latency_ms") or {}).get("p95"),
        "p95_scheduler_lag_ms": p95(lags),
        "p95_client_queue_ms": p95([t["client_queue_ms"] for t in timing if t.get("client_queue_ms") is not None]),
        "p95_arrival_to_completion_ms": p95([t["arrival_to_completion_ms"] for t in timing if t.get("arrival_to_completion_ms") is not None]),
        "live_snapshots": snapshots, "tui_render": result.get("tui_render"),
        "live_snapshots_per_measurement_second": snapshots * 1000 / elapsed_ms
        if isinstance(snapshots, int) and elapsed_ms > 0 else None,
        "cpu_ms": total_cpu, "cpu_cycles": total_cycles, "cpu_one_logical_core_percent": total_cpu / (elapsed * 10),
        "peak_working_set_bytes": peak, "memory_samples": len(samples),
        "first_working_set_bytes": samples[0]["working_set_bytes"] if samples else None,
        "last_working_set_bytes": samples[-1]["working_set_bytes"] if samples else None,
        "succeeded": result["succeeded"], "failed": result["failed"], "cancelled": result["cancelled"],
        "not_started": result["not_started"], "offered": arrivals.get("offered"),
        "rejected": len(arrivals.get("rejected", [])), "abandoned": arrivals.get("abandoned_before_dispatch"),
        "terminal_restored": restored.is_set() if mode == "tui" else None,
    }
    (output / (name + ".process.json")).write_text(json.dumps({"result": row, "samples": samples}, indent=2), encoding="utf-8")
    rows.append(row)
    print(f"{name}: {row['success_req_s']:.2f} req/s; {total_cpu:.2f} CPU ms", flush=True)
    return row

def fixture(n, concurrency, slots, first=20, tokens=4):
    return ["--requests", str(n), "--concurrency", str(concurrency), "--slots", str(slots),
            "--first-ms", str(first), "--gap-ms", "5", "--max-tokens", str(tokens), "--warmup", "2"]

series = []
for i in range(2 if quick else 6):
    pair = {}
    for mode in (("cli", "tui") if i % 2 == 0 else ("tui", "cli")):
        pair[mode] = run(f"pair-{i+1}-{mode}", fixture(32 if quick else 320, 8, 8) +
                         ["--arrival-rate", "60", "--queue", "32"], mode)
    series.append(pair)

for c in ([1, 8, 64] if quick else [1, 8, 32, 64, 128]):
    slots = min(c, 128)
    run(f"scale-c{c}", fixture(max(64, c * 4), c, slots, first=4, tokens=1))
for rate in ([160, 800] if quick else [80, 320, 1000, 2500]):
    run(f"open-r{rate}", fixture(rate * (1 if quick else 3), 32, 8, tokens=2) +
        ["--arrival-rate", str(rate), "--queue", "16"])
soak = fixture(160 if quick else 2400, 8, 8, tokens=2) + ["--arrival-rate", "60", "--queue", "32"]
run("stability", soak, timeout=80)
run("cancellation", fixture(400, 4, 4, first=90) + ["--arrival-rate", "200", "--queue", "8"], "tui", cancel=True)
recovery = run("recovery", fixture(30, 4, 4))
assert recovery["failed"] == recovery["cancelled"] == recovery["not_started"] == 0
fields = ("success_req_s", "p95_request_ms", "cpu_ms", "cpu_cycles", "peak_working_set_bytes",
          "p95_scheduler_lag_ms", "live_snapshots_per_measurement_second")
paired = {}
for key in fields:
    pairs = [(r["cli"][key], r["tui"][key]) for r in series]
    if all(a is not None and b is not None for a, b in pairs):
        paired[key] = {
            "cli_median": statistics.median(a for a, _ in pairs),
            "tui_median": statistics.median(b for _, b in pairs),
            "paired_delta_median": statistics.median(b - a for a, b in pairs),
            "paired_delta_range": [min(b - a for a, b in pairs), max(b - a for a, b in pairs)],
            "paired_delta_percent_median": statistics.median((b - a) * 100.0 / a for a, b in pairs)
            if all(a for a, _ in pairs) else None,
        }
(output / "summary.json").write_text(
    json.dumps({"metadata": metadata, "pairs": len(series), "paired": paired, "runs": rows}, indent=2),
    encoding="utf-8",
)
'@ | & $Python -X utf8 - $binary $out $mode
if ($LASTEXITCODE -ne 0) { throw "Self-benchmark failed with exit code $LASTEXITCODE." }
