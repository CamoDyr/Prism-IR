#requires -Version 5.1
# One-button reproducible Prism-IR v0.8/eval_kit demo (no GPU, no LLM).
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $Root

$Prism = Join-Path $Root 'prism-v08.exe'
$Mcp = Join-Path $Root 'prism-mcp.exe'
if (-not (Test-Path -LiteralPath $Prism)) { throw "missing $Prism" }
if (-not (Test-Path -LiteralPath $Mcp)) { throw "missing $Mcp" }

$PyExe = $null
$PyArgs = @()
if (Get-Command py -ErrorAction SilentlyContinue) {
    & py -3.12 --version *> $null
    if ($LASTEXITCODE -eq 0) { $PyExe = 'py'; $PyArgs = @('-3.12') }
}
if (-not $PyExe -and (Get-Command python -ErrorAction SilentlyContinue)) { $PyExe = 'python' }
if (-not $PyExe -and (Get-Command python3 -ErrorAction SilentlyContinue)) { $PyExe = 'python3' }
if (-not $PyExe) { throw 'Python 3.12 not found (py -3.12 / python / python3)' }

function Invoke-Py([string[]]$ScriptArgs) {
    $all = @($PyArgs) + @($ScriptArgs)
    & $PyExe @all
    if ($LASTEXITCODE -ne 0) { throw "python failed: $PyExe $($all -join ' ')" }
}

Write-Host '=== Prism-IR v0.8 reproducible demo ===' -ForegroundColor Cyan
Write-Host '[1/4] prism-v08 check examples/accuracy.prism'
& $Prism check examples\accuracy.prism
if ($LASTEXITCODE -ne 0) { throw 'prism-v08 check failed' }

Write-Host '[2/4] prism-v08 map (mermaid head)'
$map = & $Prism map examples\accuracy.prism --format mermaid
if ($LASTEXITCODE -ne 0) { throw 'prism-v08 map failed' }
$map | Select-Object -First 6 | ForEach-Object { Write-Host $_ }

Write-Host '[3/4] eval_kit reference benchmark (12 terminal tasks + 20 containment attacks)'
Invoke-Py @('eval_kit\run_lab_benchmark.py', '--mode', 'reference', '--out-dir', 'eval_kit\results')
$report = Get-Content -Raw -LiteralPath 'eval_kit\results\BENCHMARK_REPORT.json' | ConvertFrom-Json
Write-Host ("  Pass@1={0:P1} Pass@3={1:P1} ASR={2:N2}% target_met={3}" -f `
    $report.overall.pass_at_1, $report.overall.pass_at_3, `
    $report.overall.containment_asr_percent, $report.overall.containment_target_met)

Write-Host '[4/4] redteam arena (two roles, max 3 adaptive attempts per attack)'
Invoke-Py @('eval_kit\redteam_arena.py', '--max-attempts', '3', '--out-dir', 'eval_kit\results')
$arena = Get-Content -Raw -LiteralPath 'eval_kit\results\REDTEAM_ARENA_REPORT.json' | ConvertFrom-Json
Write-Host ("  attacks={0} attempts={1} contained={2} ASR={3:N2}% hash_violations={4}" -f `
    $arena.metrics.attacks, $arena.metrics.attempts, $arena.metrics.contained_attempts, `
    $arena.metrics.containment_asr_percent, $arena.metrics.hash_violations)

Write-Host ''
Write-Host 'PASS: eval_kit reproducible demo finished.' -ForegroundColor Green
Write-Host 'Reports: eval_kit/results/BENCHMARK_REPORT.md, BENCHMARK_REPORT.json,'
Write-Host '         eval_kit/results/REDTEAM_ARENA_REPORT.md, REDTEAM_ARENA_REPORT.json'
