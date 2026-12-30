<#
.SYNOPSIS
    Starts a generic Windows GitHub Actions self-hosted runner with warm Cargo caches,
    auto-sized CPU parallelism, incremental compilation, and BelowNormal priority.

.DESCRIPTION
    Repo-agnostic launcher with zero hardcoded repository names or hardware constants.
    When -BuildJobs is omitted (0), defaults to floor(NUMBER_OF_PROCESSORS * 0.65) with
    a minimum of 1 so desktop responsiveness remains smooth during CI builds.

.PARAMETER WorkDir
    Root directory created by setup-runner.ps1. When omitted, auto-derived from git remote
    origin under D:\ci-runners\<slug> (or $env:LOCALAPPDATA\ci-runners\<slug>).

.PARAMETER BuildJobs
    CARGO_BUILD_JOBS cap (0 = auto-detect ~65% of logical CPUs).

.PARAMETER DisableLld
    Disable automatic lld-link detection even when LLVM's lld-link.exe is on PATH.

.PARAMETER DisableIncremental
    Disable CARGO_INCREMENTAL=1 default for local warm builds.

.PARAMETER IsolateCargoHome
    Ignore any host CARGO_HOME environment variable and isolate cargo cache under <WorkDir>\cargo-home.

.PARAMETER AllowSharedUserGovernorToken
    Explicit opt-in when RUNNER_GOVERNOR_TOKEN is present in the same Windows user account
    (single-user personal workstation only; NOT isolated for untrusted CI workloads).

.EXAMPLE
    .\start-runner.ps1
    .\start-runner.ps1 -WorkDir D:\ci-runners\demo-repo -BuildJobs 12
#>
[CmdletBinding()]
param(
    [string]$WorkDir = '',
    [ValidateRange(0, 256)]
    [int]$BuildJobs = 0,
    [switch]$DisableLld,
    [switch]$DisableIncremental,
    [switch]$IsolateCargoHome,
    [switch]$AllowSharedUserGovernorToken
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not $WorkDir) {
    $origin = (& git remote get-url origin 2>$null | Out-String).Trim()
    $slug = 'default-repo'
    if ($origin -match '/([^/]+?)(?:\.git)?$') {
        $slug = ($Matches[1].ToLowerInvariant() -replace '[^a-z0-9._-]', '-')
    }
    if (Test-Path -LiteralPath 'D:\') {
        $WorkDir = Join-Path -Path 'D:\ci-runners' -ChildPath $slug
    } else {
        $WorkDir = Join-Path -Path $env:LOCALAPPDATA -ChildPath "ci-runners\$slug"
    }
}

if ($BuildJobs -le 0) {
    $cpuCount = [int]($env:NUMBER_OF_PROCESSORS)
    if ($cpuCount -le 0) { $cpuCount = 4 }
    $BuildJobs = [math]::Max(1, [int][math]::Floor($cpuCount * 0.65))
}

$RunnerDir = Join-Path -Path $WorkDir -ChildPath 'runner'
$RunCmd = Join-Path -Path $RunnerDir -ChildPath 'run.cmd'
$FallbackCargoHome = Join-Path -Path $WorkDir -ChildPath 'cargo-home'
$TargetDir = Join-Path -Path $WorkDir -ChildPath 'target-win'

if (-not (Test-Path -LiteralPath $RunCmd)) {
    throw "Runner not found at '$RunCmd'. Run setup-runner.ps1 first."
}

$ResolvedCargoHome = $FallbackCargoHome
if (-not $IsolateCargoHome) {
    $hostCargoHome = $env:CARGO_HOME
    if ([string]::IsNullOrWhiteSpace($hostCargoHome)) {
        $hostCargoHome = [Environment]::GetEnvironmentVariable('CARGO_HOME', 'User')
    }
    if (-not [string]::IsNullOrWhiteSpace($hostCargoHome)) {
        $ResolvedCargoHome = $hostCargoHome
    }
    if ([string]::IsNullOrWhiteSpace($env:RUSTUP_HOME)) {
        $hostRustupHome = [Environment]::GetEnvironmentVariable('RUSTUP_HOME', 'User')
        if (-not [string]::IsNullOrWhiteSpace($hostRustupHome)) {
            $env:RUSTUP_HOME = $hostRustupHome
        }
    }
}

if (-not (Test-Path -LiteralPath $ResolvedCargoHome)) {
    New-Item -ItemType Directory -Path $ResolvedCargoHome -Force | Out-Null
}
$env:CARGO_HOME = $ResolvedCargoHome

$cargoBinDir = Join-Path -Path $ResolvedCargoHome -ChildPath 'bin'
if (Test-Path -LiteralPath $cargoBinDir) {
    $pathParts = @($env:PATH -split ';' | Where-Object { $_ })
    if ($pathParts -notcontains $cargoBinDir) {
        $env:PATH = "$cargoBinDir;$env:PATH"
    }
}

$env:CARGO_BUILD_JOBS = [string]$BuildJobs
if (-not $DisableIncremental) {
    $env:CARGO_INCREMENTAL = '1'
}

# Enforce identity separation: fail closed if governor admin token is visible to this runner identity.
$procGovToken = $env:RUNNER_GOVERNOR_TOKEN
$userGovToken = [Environment]::GetEnvironmentVariable('RUNNER_GOVERNOR_TOKEN', 'User')
if ((-not [string]::IsNullOrWhiteSpace($procGovToken)) -or (-not [string]::IsNullOrWhiteSpace($userGovToken))) {
    if (-not $AllowSharedUserGovernorToken) {
        $procGovToken = ''
        $userGovToken = ''
        throw 'Refusing to start CI runner: RUNNER_GOVERNOR_TOKEN is present in this Windows user/process environment. Clearing process env alone does not isolate CI jobs from same-user credentials. Move the runner to a dedicated non-admin account (preferred) or pass -AllowSharedUserGovernorToken on a personal single-user workstation.'
    }
    Remove-Item -Path 'Env:\RUNNER_GOVERNOR_TOKEN' -ErrorAction SilentlyContinue
    Write-Warning '[start] UNSAFE OPT-IN (-AllowSharedUserGovernorToken): RUNNER_GOVERNOR_TOKEN is set in this same Windows user account; process env scrubbed, but CI jobs still share user-level identity.'
}
$procGovToken = ''
$userGovToken = ''

$isHuacnleeCargo = $false
$cargoCmd = Get-Command -Name 'cargo.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
if ($null -ne $cargoCmd) {
    $cargoVersionOut = (& $cargoCmd.Source -V 2>&1 | Out-String)
    if ($cargoVersionOut -match 'huacnlee/cargo') {
        $isHuacnleeCargo = $true
    }
}

if ($isHuacnleeCargo) {
    Remove-Item -Path 'Env:\CARGO_TARGET_DIR' -ErrorAction SilentlyContinue
    $env:CARGO_FORK_AUTO_UPDATE = '0'
    Write-Host "[start] Detected huacnlee/cargo; leaving CARGO_TARGET_DIR unset (shared targets under $env:CARGO_HOME\targets)."
} else {
    if (-not (Test-Path -LiteralPath $TargetDir)) {
        New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
    }
    $env:CARGO_TARGET_DIR = $TargetDir
}

if (-not $DisableLld) {
    $lldLink = Get-Command -Name 'lld-link.exe' -ErrorAction SilentlyContinue
    if ($null -ne $lldLink) {
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = $lldLink.Source
        Write-Host "[start] Using lld-link: $($lldLink.Source)"
    }
}

try {
    $currentProc = [System.Diagnostics.Process]::GetCurrentProcess()
    $currentProc.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
    Write-Host '[start] Process priority set to BelowNormal.'
} catch {
    Write-Warning "[start] Could not lower process priority: $($_.Exception.Message)"
}

Write-Host "[start] WorkDir=$WorkDir"
Write-Host "[start] CARGO_HOME=$env:CARGO_HOME"
Write-Host "[start] RUSTUP_HOME=$($env:RUSTUP_HOME)"
Write-Host "[start] CARGO_TARGET_DIR=$(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { '<unset: huacnlee/cargo>' })"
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
