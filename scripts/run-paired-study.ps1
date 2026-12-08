[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $PulseExe,
    [Parameter(Mandatory)] [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $ExpectedPulseSha256,
    [Parameter(Mandatory)] [string] $Output,
    [string] $ExpectedPulseVersion = '1.2.1',
    [string] $ExpectedOllamaVersion = '0.40.21',
    [string] $ExpectedGpu = 'AMD Radeon RX 9070 XT',
    [ValidateRange(1,8)] [int] $Pairs = 2,
    [ValidateRange(16,24)] [int] $Requests = 16,
    [ValidateRange(30,300)] [int] $SecondsPerPoint = 135,
    [ValidateRange(90,1800)] [int] $TotalSeconds = 780,
    [switch] $Pilot
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'This harness is verified on Windows only.' }
$exe = (Resolve-Path -LiteralPath $PulseExe).Path
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
if (Test-Path -LiteralPath $out) { throw 'Choose a new output directory.' }
$sha = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($sha -ine $ExpectedPulseSha256) { throw 'Pulse binary SHA-256 does not match.' }
$pulseVersion = (& $exe --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $pulseVersion -ne "pulse $ExpectedPulseVersion") { throw 'Pulse binary version does not match.' }
$ollama = (Get-Command ollama.exe).Source
$model = 'gemma3:4b'
$digest = '68ceab7e468a31c988b44d5a4984a0e21f58c4f7158c6ce29c1804babac38df7'
$quantization = 'Q4_K_M'
$context = 4096
$slots = 2
$maxTokens = 24
$warmup = 2
$seed = 42
$timeout = 20000
$fullSlo = 4500
$firstSlo = 2400
$errorSlo = '0.01'
$utf8 = [Text.UTF8Encoding]::new($false)
$inv = [Globalization.CultureInfo]::InvariantCulture

function Write-JsonFile([string] $Path, $Value) {
    [IO.File]::WriteAllText($Path, (ConvertTo-Json -InputObject $Value -Depth 14), $utf8)
}

function Write-CsvFile([string] $Path, $Rows) {
    if (@($Rows).Count -eq 0) { return }
    $lines = @($Rows | ForEach-Object {
        $row = [ordered]@{}
        foreach ($p in $_.PSObject.Properties) {
            $row[$p.Name] = if ($p.Value -is [IFormattable]) { $p.Value.ToString($null, $inv) } else { $p.Value }
        }
        [pscustomobject]$row
    } | ConvertTo-Csv | Where-Object { $_ -notmatch '^#TYPE ' })
    [IO.File]::WriteAllLines($Path, [string[]]$lines, $utf8)
}

function Get-GpuState {
    $device = Get-CimInstance Win32_PnPEntity -Filter "PNPClass='Display'" |
        Where-Object Name -eq $ExpectedGpu | Select-Object -First 1
    $driver = Get-CimInstance Win32_VideoController |
        Where-Object Name -eq $ExpectedGpu | Select-Object -First 1
    if (!$device -or $device.ConfigManagerErrorCode -ne 0) {
        throw 'Expected discrete GPU is unavailable or has a Windows device problem.'
    }
    [pscustomobject]@{ name = $device.Name; status = $device.Status; problem_code = $device.ConfigManagerErrorCode; driver_version = $driver.DriverVersion }
}

function Get-LoopbackPort {
    $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    try { $l.Start(); return $l.LocalEndpoint.Port } finally { $l.Stop() }
}

function Get-Placement([string] $Base, [string] $Log, [bool] $Gpu) {
    $ps = Invoke-RestMethod "$Base/api/ps" -TimeoutSec 5
    $m = @($ps.models | Where-Object { $_.name -eq $model }) | Select-Object -First 1
    if (!$m -or $m.context_length -ne $context -or $m.digest -ne $digest -or $m.details.quantization_level -ne $quantization) {
        throw 'Runner context, digest or quantization differs from the experimental configuration.'
    }
    $lines = @(Get-Content -LiteralPath $Log | Where-Object { $_ -match 'inference compute|offloaded \d+/\d+|kernel image' })
    $deviceLines = @($lines | Where-Object { $_ -match 'inference compute' -and $_ -match [regex]::Escape($ExpectedGpu) -and $_ -match 'ROCm' })
    $offload = @($lines | Select-String -Pattern 'offloaded (\d+)/(\d+)' | ForEach-Object {
        [pscustomobject]@{ loaded = [int]$_.Matches[0].Groups[1].Value; total = [int]$_.Matches[0].Groups[2].Value }
    }) | Select-Object -Last 1
    if ($Gpu) {
        if ($m.size -le 0 -or $m.size -ne $m.size_vram -or !$deviceLines.Count -or !$offload -or $offload.loaded -le 0 -or $offload.loaded -ne $offload.total) {
            throw 'Discrete GPU placement requires ROCm device, full VRAM placement, and all layers offloaded.'
        }
    } elseif ($m.size_vram -ne 0) {
        throw 'CPU-only placement was not verified.'
    }
    [pscustomobject]@{
        model = $m.name; digest = $m.digest; quantization = $m.details.quantization_level
        context = $m.context_length; reported_size_bytes = $m.size; reported_vram_bytes = $m.size_vram
        discrete_rocm_detected = [bool]$deviceLines.Count; offload = $offload
        # Paths, environment values and IDs in arbitrary runner log lines are not exported.
        runner_evidence = @($lines | ForEach-Object {
            $evidence = [ordered]@{}
            if ($_ -match 'time=(\S+)') { $evidence['logged_time'] = $Matches[1] }
            if ($_ -match 'offloaded (\d+)/(\d+)') { $evidence['offloaded_layers'] = $Matches[0] }
            if ($_ -match 'inference compute' -and $_ -match [regex]::Escape($ExpectedGpu) -and $_ -match 'ROCm') {
                $evidence['device'] = $ExpectedGpu; $evidence['backend'] = 'ROCm'
            }
            if ($_ -match 'kernel image') { $evidence['error'] = 'Runner reported a kernel image error' }
            if ($evidence.Contains('device') -or $evidence.Contains('offloaded_layers') -or $evidence.Contains('error')) { [pscustomobject]$evidence }
        })
    }
}

function Stop-OwnedOllama($Process) {
    if (!$Process -or $Process.HasExited) { return }
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Process.Id)" |
        Where-Object { $_.Name -match '^(ollama|llama-server)\.exe$' -and $_.CreationDate -ge $Process.StartTime })
    Stop-Process -InputObject $Process -ErrorAction SilentlyContinue
    foreach ($child in $children) {
        $current = Get-CimInstance Win32_Process -Filter "ProcessId=$($child.ProcessId)" -ErrorAction SilentlyContinue
        if ($current -and $current.ParentProcessId -eq $Process.Id -and $current.CreationDate -eq $child.CreationDate) {
            Stop-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
        }
    }
}

function Get-Median($Values) {
    $s = @($Values | Where-Object { $null -ne $_ } | Sort-Object)
    if ($s.Count -eq 0) { return $null }
    $m = [int][math]::Floor($s.Count / 2)
    if ($s.Count % 2 -eq 1) { return [double]$s[$m] }
    return ([double]$s[$m - 1] + [double]$s[$m]) / 2.0
}

$null = New-Item -ItemType Directory -Path $out
Copy-Item -LiteralPath $PSCommandPath -Destination (Join-Path $out 'reproduce.ps1')
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash.ToLowerInvariant()
$labels = @('Airfield','Bakery','Cinema','Desktop','Engine','Factory','Garden','Harbor','Island','Junction','Kitchen','Library','Museum','Network','Office','Platform','Quarry','Railway','Station','Terminal','University','Valley','Workshop','Yard')
$stem = 'Explain how batching changes the performance of an interactive inference service. Give one short trade-off and a measurable criterion.'
$detail = 'An engineering team operates one local model server. Interactive users send short requests while scheduled indexing jobs send longer prompts. The same GPUs handle prefill and decode. The queue is bounded; clients time out after their deadline. Separate server telemetry reports cache occupancy, GPU utilization and generated tokens. Workload clients do not assume one network event equals one token. Operators compare request latency percentiles, successful throughput, and service-compliant throughput across the same test settings.'
$detailed = (1..8 | ForEach-Object { "Fact $($_): $detail" }) -join ' '
$inputHashes = [ordered]@{}
foreach ($workload in @('short','long')) {
    $prompts = foreach ($label in $labels[0..($Requests-1)]) {
        $prompt = if ($workload -eq 'long') { "$($label): $detailed $stem" } else { "$($label): $stem" }
        @{prompt=$prompt} | ConvertTo-Json -Compress
    }
    $file = Join-Path $out "$workload.jsonl"
    [IO.File]::WriteAllLines($file, [string[]]$prompts, $utf8)
    $inputHashes[$workload] = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
}
$gpuBefore = Get-GpuState
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
$os = Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber
if ($Pilot) { $Pairs = 1 }
$levels = if ($Pilot) { @(8) } else { @(1,4,8) }
$shaOllama = (Get-FileHash -LiteralPath $ollama -Algorithm SHA256).Hash.ToLowerInvariant()
Write-JsonFile (Join-Path $out 'design.json') ([ordered]@{
    started_utc = [DateTime]::UtcNow.ToString('o')
    purpose = if ($Pilot) { 'dimensioning pilot' } else { 'corrected paired study' }
    pulse_version = $pulseVersion; pulse_sha256 = $sha; harness_sha256 = $scriptHash
    expected_ollama_version = $ExpectedOllamaVersion; ollama_sha256 = $shaOllama
    os = $os; cpu = $cpu; ram_bytes = $ram; gpu = $gpuBefore
    model = $model; digest = $digest; quantization = $quantization
    context = $context; server_slots = $slots; requests_per_point = $Requests; levels = @($levels)
    warmup_per_point = $warmup; temperature = 0; seed = $seed; max_output_tokens = $maxTokens
    request_timeout_ms = $timeout; seconds_per_point = $SecondsPerPoint; total_seconds = $TotalSeconds; pairs_planned = $Pairs
    slo = @{ full_ms = $fullSlo; first_content_ms = $firstSlo; max_error_rate = 0.01 }
    placement = 'CPU masks accelerators; GPU uses ROCm only and requires verified full offload'
    ordering = 'Odd pairs CPU then GPU, short then long, ascending levels. Even pairs reverse all three. Single-level calls prevent internal reordering.'
    cache = 'Unique early topic labels per dataset. Warm-up shares the first two measured prompts. Same restarted process policy per condition; prior points in a session can affect caches.'
    token_counts = 'Backend reported per successful response. First content is not token timing.'
    input_sha256 = $inputHashes
})

$envNames = @('OLLAMA_HOST','OLLAMA_CONTEXT_LENGTH','OLLAMA_NUM_PARALLEL','OLLAMA_VULKAN','OLLAMA_NO_CLOUD',
    'OLLAMA_IGPU_ENABLE','OLLAMA_KEEP_ALIVE','OLLAMA_MAX_LOADED_MODELS','HIP_VISIBLE_DEVICES','ROCR_VISIBLE_DEVICES',
    'CUDA_VISIBLE_DEVICES','PULSE_MODEL_REVISION','PULSE_CPU','PULSE_BACKEND_VERSION','PULSE_QUANTIZATION',
    'PULSE_RAM','PULSE_GPU','PULSE_RUNTIME','OLLAMA_DEBUG')
$oldEnv = @{}
foreach ($name in $envNames) { $oldEnv[$name] = [Environment]::GetEnvironmentVariable($name,'Process') }
$rows = [Collections.Generic.List[object]]::new()
$jobs = [Collections.Generic.List[object]]::new()
$clock = [Diagnostics.Stopwatch]::StartNew()
try {
    $env:OLLAMA_CONTEXT_LENGTH = "$context"; $env:OLLAMA_NUM_PARALLEL = "$slots"
    $env:OLLAMA_VULKAN = '0'; $env:OLLAMA_NO_CLOUD = '1'; $env:OLLAMA_IGPU_ENABLE = '0'
    $env:OLLAMA_KEEP_ALIVE = '5m'; $env:OLLAMA_MAX_LOADED_MODELS = '1'; $env:OLLAMA_DEBUG = '0'
    $env:PULSE_MODEL_REVISION = $digest; $env:PULSE_CPU = $cpu
    $env:PULSE_BACKEND_VERSION = "Ollama $ExpectedOllamaVersion"
    $env:PULSE_QUANTIZATION = $quantization; $env:PULSE_RAM = "$ram bytes"
    :Study foreach ($pair in 1..$Pairs) {
        $odd = ($pair % 2 -eq 1)
        $conditions = if ($odd) { @('cpu','gpu') } else { @('gpu','cpu') }
        $workloads = if ($odd) { @('short','long') } else { @('long','short') }
        $orderedLevels = if ($odd) { @($levels) } else { @($levels | Sort-Object -Descending) }
        foreach ($condition in $conditions) {
            if ($clock.Elapsed.TotalSeconds -ge $TotalSeconds) { break Study }
            $gpu = $condition -eq 'gpu'
            $env:HIP_VISIBLE_DEVICES = if ($gpu) { $null } else { '-1' }
            $env:ROCR_VISIBLE_DEVICES = if ($gpu) { $null } else { '-1' }
            $env:CUDA_VISIBLE_DEVICES = if ($gpu) { $null } else { '-1' }
            $env:PULSE_GPU = if ($gpu) { $ExpectedGpu } else { 'None (CPU only)' }
            $env:PULSE_RUNTIME = if ($gpu) { "ROCm; ctx=$context, slots=$slots" } else { "CPU; ctx=$context, slots=$slots" }
            $before = Get-GpuState
            $port = Get-LoopbackPort
            $env:OLLAMA_HOST = "127.0.0.1:$port"
            $base = "http://$env:OLLAMA_HOST"
            $target = Join-Path $out "pair-$pair-$condition"
            $null = New-Item -ItemType Directory -Path $target
            $logs = Join-Path $env:TEMP ('pulse-rc-' + [Guid]::NewGuid().ToString('N'))
            $proc = $null
            $beforePlacement = $null
            $afterPlacement = $null
            $jobStart = [DateTime]::UtcNow
            try {
                $proc = Start-Process -FilePath $ollama -ArgumentList 'serve' -RedirectStandardOutput "$logs.out" -RedirectStandardError "$logs.err" -WindowStyle Hidden -PassThru
                $version = $null
                for ($i=0; $i -lt 30; $i++) {
                    if ($proc.HasExited) { break }
                    try { $version = Invoke-RestMethod "$base/api/version" -TimeoutSec 1; break } catch { Start-Sleep -Milliseconds 250 }
                }
                $listener = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
                if ($proc.HasExited -or $version.version -ne $ExpectedOllamaVersion -or -not ($listener.OwningProcess -contains $proc.Id)) {
                    throw 'Could not verify local server readiness, version and port ownership.'
                }
                $t = Invoke-RestMethod "$base/api/tags" -TimeoutSec 4
                if (-not (@($t.models | Where-Object { $_.name -eq $model -and $_.digest -eq $digest -and $_.details.quantization_level -eq $quantization }).Count)) {
                    throw 'Pinned local model is not available; no download was attempted.'
                }
                $body = @{model=$model;prompt='List one word about inference.';stream=$false;keep_alive='5m';options=@{num_ctx=$context;num_predict=4;temperature=0;seed=$seed}} | ConvertTo-Json -Depth 4
                $probe = Invoke-RestMethod "$base/api/generate" -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 45
                if (!$probe.done) { throw 'Placement probe did not complete.' }
                $beforePlacement = Get-Placement $base "$logs.err" $gpu
                Write-JsonFile (Join-Path $target 'placement-before.json') $beforePlacement
                foreach ($workload in $workloads) {
                    $dir = New-Item -ItemType Directory -Path (Join-Path $target $workload)
                    foreach ($c in $orderedLevels) {
                        $remaining = $TotalSeconds - [int][Math]::Ceiling($clock.Elapsed.TotalSeconds)
                        if ($remaining -le 0) { break Study }
                        $pointSeconds = [Math]::Min($SecondsPerPoint,$remaining)
                        $pointDir = Join-Path $dir.FullName "c$c"
                        Write-Host "Pair $pair/$Pairs | $condition | $workload | concurrency $c ($Requests requests)"
                        & $exe capacity --backend ollama --model $model --endpoint "$base/api/chat" --dataset (Join-Path $out "$workload.jsonl") --levels "$c" --repeat 1 --requests $Requests --warmup $warmup --max-tokens $maxTokens --temperature 0 --seed $seed --timeout-ms $timeout --budget ($Requests+$warmup) --seconds $pointSeconds --max-end-to-end-ms $fullSlo --max-first-content-ms $firstSlo --max-error-rate $errorSlo --dir $pointDir
                        $code = $LASTEXITCODE
                        $raw = Join-Path $pointDir "c$c-r1.json"
                        $summary = Join-Path $pointDir 'capacity.json'
                        $row = [ordered]@{pair=$pair; condition=$condition; workload=$workload; requested_concurrency=$c; planned=$Requests; exit_code=$code; state='missing'; report="$($target | Split-Path -Leaf)/$workload/c$c/c$c-r1.json"}
                        if ((Test-Path -LiteralPath $raw) -and (Test-Path -LiteralPath $summary)) {
                            $r = Get-Content -LiteralPath $raw -Raw | ConvertFrom-Json
                            $s = Get-Content -LiteralPath $summary -Raw | ConvertFrom-Json
                            $p = @($s.points)[0]
                            if ($r.scenario.concurrency -ne $c -or $r.scenario.requests -ne $Requests -or $r.scenario.model -ne $model -or $r.scenario.backend -ne 'ollama' -or
                                $r.scenario.warmup -ne $warmup -or $r.scenario.max_tokens -ne $maxTokens -or $r.scenario.temperature -ne 0 -or
                                $r.scenario.seed -ne $seed -or $r.scenario.timeout_ms -ne $timeout -or $r.provenance -ne 'measured_endpoint' -or
                                $r.started -ne ($r.succeeded+$r.failed+$r.cancelled) -or $r.started+$r.not_started -ne $Requests -or @($r.requests).Count -ne $r.started) {
                                throw 'Measured output does not match the requested configuration or accounting.'
                            }
                            $inputTokens = @($r.requests | Where-Object { $null -eq $_.fault -and $null -ne $_.input_tokens } | ForEach-Object input_tokens | Sort-Object)
                            $row.state = if ($code -ne 0 -or $r.interrupted -or $r.started -ne $Requests) { 'incomplete' } elseif ($r.peak_in_flight -lt $c) { 'target_not_reached' } elseif ($r.warmup_completed -ne $warmup) { 'warmup_problem' } else { 'complete' }
                            $row['observed_peak'] = $r.peak_in_flight
                            $row['dispatched'] = $r.started
                            $row['successful'] = $r.succeeded
                            $row['failed'] = $r.failed
                            $row['timeouts'] = @($r.requests | Where-Object { $_.fault -eq 'timeout' }).Count
                            $row['cancelled'] = $r.cancelled
                            $row['not_started'] = $r.not_started
                            $row['warmup_completed'] = $r.warmup_completed
                            $row['warmup_failed'] = $r.warmup_failed
                            $row['elapsed_ms'] = $r.elapsed_ms
                            $row['req_per_s'] = $p.successful_per_second
                            $row['output_tok_per_s'] = $p.output_tokens_per_second
                            $row['output_usage_coverage'] = $r.metrics.successful_with_output_usage
                            $row['server_decode_tok_per_s'] = $r.metrics.server_decode_tokens_per_second
                            $row['goodput'] = $p.slo.goodput
                            $row['latency_p50_ms'] = $r.metrics.latency_ms.p50
                            $row['latency_p95_ms'] = $r.metrics.latency_ms.p95
                            $row['latency_n'] = $r.metrics.latency_ms.count
                            $row['first_content_p95_ms'] = $p.first_content_p95_ms
                            $row['first_content_n'] = $r.metrics.first_content_ms.count
                            $row['stream_gap_p95_ms'] = $r.metrics.content_event_gap_ms.p95
                            $row['slo_compliant'] = $p.slo.compliant
                            $row['slo_settled'] = $p.slo.settled
                            $row['slo_verdict'] = $p.slo.verdict
                            $row['error_rate'] = $p.error_rate
                            $row['input_token_count_n'] = $inputTokens.Count
                            $row['input_tokens_min'] = if ($inputTokens.Count) { $inputTokens[0] }
                            $row['input_tokens_median'] = Get-Median $inputTokens
                            $row['input_tokens_max'] = if ($inputTokens.Count) { $inputTokens[-1] }
                            $row['workload_fingerprint'] = $r.workload.fingerprint_fnv1a64
                        }
                        $rows.Add([pscustomobject]$row)
                        if ($row.state -ne 'complete') { Write-Warning "Point $workload/c$c ended $($row.state); original output retained." }
                    }
                }
                $afterPlacement = Get-Placement $base "$logs.err" $gpu
                $after = Get-GpuState
                if ($after.driver_version -ne $before.driver_version) { throw 'GPU driver changed during a condition.' }
                Write-JsonFile (Join-Path $target 'placement-after.json') ([ordered]@{
                    measured_placement=$afterPlacement; device_before=$before; device_after=$after; backend_version=$version.version
                    started_utc=$jobStart.ToString('o'); completed_utc=[DateTime]::UtcNow.ToString('o')
                })
                $jobs.Add([pscustomobject]@{ pair=$pair; condition=$condition; placement_verified=$true })
            } finally {
                Stop-OwnedOllama $proc
                foreach($suffix in @('.out','.err')) {
                    $f="$logs$suffix"
                    if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -ErrorAction SilentlyContinue }
                }
                Start-Sleep -Milliseconds 700
            }
        }
    }
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name,$oldEnv[$name],'Process') }
    $columns = @($rows | ForEach-Object {$_.PSObject.Properties.Name} | Select-Object -Unique)
    $rectangular = foreach ($r in $rows) {
        $row = [ordered]@{}
        foreach ($name in $columns) { $row[$name] = $r.$name }
        [pscustomobject]$row
    }
    Write-JsonFile (Join-Path $out 'points.json') @($rows.ToArray())
    Write-CsvFile (Join-Path $out 'points.csv') $rectangular
    $pairsOut = foreach ($workload in @('short','long')) {
        foreach ($c in $levels) {
            $matches = @(foreach ($pair in 1..$Pairs) {
                $good = @(foreach ($mode in @('cpu','gpu')) {
                    if (@($jobs | Where-Object { $_.pair -eq $pair -and $_.condition -eq $mode -and $_.placement_verified }).Count -ne 1) { continue }
                    $rows | Where-Object { $_.pair -eq $pair -and $_.condition -eq $mode -and $_.workload -eq $workload -and $_.requested_concurrency -eq $c -and $_.state -eq 'complete' }
                })
                if ($good.Count -eq 2 -and $good[0].workload_fingerprint -eq $good[1].workload_fingerprint) {
                    [pscustomobject]@{cpu=$good[0];gpu=$good[1]}
                }
            })
            $pairedRates = @($matches | ForEach-Object { $_.gpu.req_per_s - $_.cpu.req_per_s })
            $pairedGood = @($matches | Where-Object { $null -ne $_.cpu.goodput -and $null -ne $_.gpu.goodput } | ForEach-Object { $_.gpu.goodput - $_.cpu.goodput })
            [pscustomobject]@{
                workload=$workload; concurrency=$c; complete_pairs=$matches.Count
                completed_cpu_requests=if($matches.Count){($matches.cpu | Measure-Object successful -Sum).Sum}
                completed_gpu_requests=if($matches.Count){($matches.gpu | Measure-Object successful -Sum).Sum}
                cpu_req_per_s_median=Get-Median @($matches.cpu.req_per_s)
                gpu_req_per_s_median=Get-Median @($matches.gpu.req_per_s)
                cpu_goodput_median=Get-Median @($matches.cpu.goodput | Where-Object { $null -ne $_ })
                gpu_goodput_median=Get-Median @($matches.gpu.goodput | Where-Object { $null -ne $_ })
                cpu_p95_ms_median=Get-Median @($matches.cpu.latency_p95_ms | Where-Object { $null -ne $_ })
                gpu_p95_ms_median=Get-Median @($matches.gpu.latency_p95_ms | Where-Object { $null -ne $_ })
                cpu_slo_compliant=if($matches.Count){($matches.cpu | Measure-Object slo_compliant -Sum).Sum}
                gpu_slo_compliant=if($matches.Count){($matches.gpu | Measure-Object slo_compliant -Sum).Sum}
                cpu_slo_settled=if($matches.Count){($matches.cpu | Measure-Object slo_settled -Sum).Sum}
                gpu_slo_settled=if($matches.Count){($matches.gpu | Measure-Object slo_settled -Sum).Sum}
                paired_req_per_s_gain_median=Get-Median $pairedRates
                paired_req_per_s_gain_min=if($pairedRates.Count){($pairedRates | Measure-Object -Minimum).Minimum}
                paired_req_per_s_gain_max=if($pairedRates.Count){($pairedRates | Measure-Object -Maximum).Maximum}
                paired_goodput_gain_median=Get-Median $pairedGood
                statistical_conclusion='Descriptive; no paired inferential model applied'
            }
        }
    }
    Write-JsonFile (Join-Path $out 'paired-summary.json') @($pairsOut)
    Write-CsvFile (Join-Path $out 'paired-summary.csv') $pairsOut
    $allExpected = $Pairs * 2 * 2 * @($levels).Count
    Write-JsonFile (Join-Path $out 'status.json') ([ordered]@{
        planned_runs=$allExpected; observed_runs=$rows.Count; placement_verified_conditions=$jobs.Count
        effectively_loaded_complete_runs=@($rows | Where-Object state -eq 'complete').Count
        complete=($rows.Count -eq $allExpected -and $jobs.Count -eq $Pairs*2 -and @($rows | Where-Object state -ne 'complete').Count -eq 0)
        finished_utc=[DateTime]::UtcNow.ToString('o')
    })
    $hashes=Get-ChildItem -LiteralPath $out -Recurse -File | Sort-Object FullName | ForEach-Object {
        (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() +
            '  ' + $_.FullName.Substring($out.Length+1).Replace('\','/')
    }
    [IO.File]::WriteAllLines((Join-Path $out 'SHA256SUMS.txt'), [string[]]$hashes, $utf8)
}
