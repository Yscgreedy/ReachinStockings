<#
.SYNOPSIS
    Starts the local Windows GitHub Actions self-hosted runner with warm Cargo caches,
    bounded CPU parallelism, and BelowNormal process priority.

.DESCRIPTION
    Tuned for AMD Ryzen 9 7945HX (16C/32T), 32 GB RAM, NVIDIA RTX 4060 Laptop GPU,
    and persistent storage on D:\reachin-ci-runner.

.PARAMETER WorkDir
    Root directory created by setup-runner.ps1. Default: D:\reachin-ci-runner

.PARAMETER BuildJobs
    CARGO_BUILD_JOBS cap so desktop responsiveness stays smooth during CI builds. Default: 20

.PARAMETER DisableLld
    Disable automatic lld-link detection even when LLVM's lld-link.exe is on PATH.

.PARAMETER DisableIncremental
    Keep CARGO_INCREMENTAL unset (or overridden to 0) instead of enabling warm local incremental builds.

.EXAMPLE
    .\start-runner.ps1
    .\start-runner.ps1 -WorkDir D:\reachin-ci-runner -BuildJobs 16
#>
[CmdletBinding()]
param(
    [string]$WorkDir = 'D:\reachin-ci-runner',
    [ValidateRange(1, 32)]
    [int]$BuildJobs = 20,
    [switch]$DisableLld,
    [switch]$DisableIncremental
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RunnerDir = Join-Path -Path $WorkDir -ChildPath 'runner'
$RunCmd = Join-Path -Path $RunnerDir -ChildPath 'run.cmd'
$CargoHome = Join-Path -Path $WorkDir -ChildPath 'cargo-home'
$TargetDir = Join-Path -Path $WorkDir -ChildPath 'target-win'

if (-not (Test-Path -LiteralPath $RunCmd)) {
    throw "Runner not found at '$RunCmd'. Run setup-runner.ps1 first."
}

# Ensure persistent cache directories exist
foreach ($dir in @($CargoHome, $TargetDir)) {
    if (-not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }
}

# Export warm Cargo environment to the runner and all spawned job processes
$env:CARGO_HOME = $CargoHome
$env:CARGO_TARGET_DIR = $TargetDir
$env:CARGO_BUILD_JOBS = [string]$BuildJobs
if (-not $DisableIncremental) {
    $env:CARGO_INCREMENTAL = '1'
}

# Auto-detect lld-link for faster MSVC linking (unless disabled)
if (-not $DisableLld) {
    $lldLink = Get-Command -Name 'lld-link.exe' -ErrorAction SilentlyContinue
    if ($null -ne $lldLink) {
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $lldLink.Source
        Write-Host "[start] Using lld-link: $($lldLink.Source)"
    }
}

# Keep desktop responsive while CI compiles Rust crates
try {
    $currentProc = [System.Diagnostics.Process]::GetCurrentProcess()
    $currentProc.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
    Write-Host '[start] Process priority set to BelowNormal.'
} catch {
    Write-Warning "[start] Could not lower process priority: $($_.Exception.Message)"
}

Write-Host "[start] CARGO_HOME=$env:CARGO_HOME"
Write-Host "[start] CARGO_TARGET_DIR=$env:CARGO_TARGET_DIR"
Write-Host "[start] CARGO_BUILD_JOBS=$env:CARGO_BUILD_JOBS"
Write-Host "[start] CARGO_INCREMENTAL=$($env:CARGO_INCREMENTAL)"
Write-Host "[start] Launching runner from $RunnerDir ..."

Push-Location -LiteralPath $RunnerDir
try {
    & $RunCmd
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
