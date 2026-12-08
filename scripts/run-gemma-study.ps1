[CmdletBinding()]
param(
    [string]$Model = 'gemma3:4b',
    [uri]$Endpoint = 'http://127.0.0.1:11434/api/chat',
    [string]$Output = 'gemma-study'
)

$ErrorActionPreference = 'Stop'
if (-not $Endpoint.IsLoopback -or $Endpoint.AbsolutePath -ne '/api/chat') {
    throw 'Select the /api/chat endpoint of a local Ollama server.'
}
$repo = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $repo 'target/release/pulse.exe'
if (-not (Test-Path -LiteralPath $bin)) {
    throw 'Build Pulse first: cargo build --locked --release'
}
if (Test-Path -LiteralPath $Output) { throw 'Output already exists; choose a fresh directory.' }
New-Item -ItemType Directory -Path $Output | Out-Null
$out = (Resolve-Path -LiteralPath $Output).Path
$basePrompt = 'Explain how batching changes the performance of an interactive inference service. Give one short trade-off and a measurable criterion.'
$context = 'An engineering team operates one local model server. Interactive users send short requests while scheduled indexing jobs send longer prompts. The same GPUs handle prefill and decode. The queue is bounded; clients time out after their deadline. Separate server telemetry reports cache occupancy, GPU utilization and generated tokens. Workload clients do not assume one network event equals one token. Operators compare request latency percentiles, successful throughput, and service-compliant throughput across the same test settings.'
$utf = [Text.UTF8Encoding]::new($false)
$short = Join-Path $out 'short.jsonl'
$long = Join-Path $out 'long.jsonl'
[IO.File]::WriteAllLines($short,[string[]](1..8 | ForEach-Object { @{prompt="$basePrompt Scenario $_."}|ConvertTo-Json -Compress }),$utf)
[IO.File]::WriteAllLines($long,[string[]](1..8 | ForEach-Object { @{prompt=((1..8 | ForEach-Object {"Fact ${_}: $context"}) -join ' ')+" Scenario $_. "+$basePrompt}|ConvertTo-Json -Compress }),$utf)

$authority = $Endpoint.GetLeftPart([UriPartial]::Authority)
try {
    $oldHost = $env:OLLAMA_HOST
    $env:OLLAMA_HOST = $authority
    $version = Invoke-RestMethod -Uri "$authority/api/version" -TimeoutSec 5
    $modelInfo = (& ollama show $Model | Out-String)
    if ($LASTEXITCODE -ne 0) { throw 'The requested model is not installed. No download was attempted.' }
    $modelInfo | Set-Content -LiteralPath (Join-Path $out 'model.txt') -Encoding utf8
    $rev = (& ollama list | Out-String) -split '\r?\n' | Where-Object { $_ -match ('^'+[regex]::Escape($Model)+'\s+') }
    $rev | Set-Content -LiteralPath (Join-Path $out 'model-revision.txt') -Encoding utf8
    [ordered]@{
        captured_utc = [DateTime]::UtcNow.ToString('o')
        version = $version.version
        measured_desktop_cpu = (Get-CimInstance Win32_Processor).Name
        installed_gpu = @((Get-CimInstance Win32_VideoController).Name)
        installed_ram_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
        os = (Get-CimInstance Win32_OperatingSystem).Caption
        model = $Model
        gpu_use = 'See processor.txt; installed GPU is not evidence of acceleration.'
    }|ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $out 'metadata.json') -Encoding utf8
    foreach($d in @(@('short',$short),@('long',$long))) {
        & $bin capacity --backend ollama --model $Model --endpoint $Endpoint.AbsoluteUri --dataset $d[1] --levels '1,2,4,8' --repeat 2 --requests 8 --warmup 2 --max-tokens 24 --seed 42 --timeout-ms 20000 --budget 80 --seconds 160 --max-end-to-end-ms 4500 --max-first-content-ms 2400 --max-error-rate 0.01 --dir (Join-Path $out $d[0])
        $code = $LASTEXITCODE
        & ollama ps | Add-Content -LiteralPath (Join-Path $out 'processor.txt') -Encoding utf8
        if ($code -ne 0) { throw "Study $($d[0]) returned $code. Any partial results were preserved." }
    }
} finally {
    $env:OLLAMA_HOST = $oldHost
}
