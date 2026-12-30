<#
.SYNOPSIS
    Prepares and optionally registers a local Windows GitHub Actions self-hosted runner
    for Yscgreedy/ReachinStockings (tuned for Ryzen 9 7945HX, 32 GB RAM, RTX 4060, D: drive).

.DESCRIPTION
    Creates persistent workspace directories on D:\reachin-ci-runner (warm Cargo cache and
    target directory), downloads the official GitHub Actions Windows x64 runner archive when
    requested, and optionally registers the runner and/or an on-logon Scheduled Task.

    Safe by default: this script does NOT register a live runner unless -Token is explicitly
    provided, and does NOT create a Scheduled Task unless -InstallStartupTask is passed.

.PARAMETER WorkDir
    Root directory for the runner, Cargo cache, and warm target dir. Default: D:\reachin-ci-runner

.PARAMETER RepoUrl
    GitHub repository URL. Default: https://github.com/Yscgreedy/ReachinStockings

.PARAMETER RunnerName
    Name shown in GitHub Actions -> Runners. Default: win-7945hx-local

.PARAMETER Labels
    Comma-separated runner labels. Default: self-hosted,windows,x64,local-7945hx,rtx4060

.PARAMETER RunnerVersion
    GitHub Actions runner release version to download. Default: 2.323.0

.PARAMETER RunnerSha256
    Optional expected SHA-256 hash for the downloaded runner zip (recommended for pinning).

.PARAMETER Token
    Short-lived GitHub Actions runner registration token. If omitted, config.cmd is skipped.

.PARAMETER InstallStartupTask
    When set, registers a Windows Scheduled Task (AtLogOn, BelowNormal priority) to invoke
    start-runner.ps1 automatically. Requires user confirmation via this explicit switch.

.EXAMPLE
    .\setup-runner.ps1 -WorkDir D:\reachin-ci-runner
    .\setup-runner.ps1 -Token "<REG_TOKEN>" -RunnerSha256 "<SHA256>" -InstallStartupTask
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$WorkDir = 'D:\reachin-ci-runner',
    [string]$RepoUrl = 'https://github.com/Yscgreedy/ReachinStockings',
    [string]$RunnerName = 'win-7945hx-local',
    [string]$Labels = 'self-hosted,windows,x64,local-7945hx,rtx4060',
    [string]$RunnerVersion = '2.323.0',
    [string]$RunnerSha256 = '',
    [string]$Token = '',
    [switch]$InstallStartupTask
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RunnerDir = Join-Path -Path $WorkDir -ChildPath 'runner'
$RunnerWorkDir = Join-Path -Path $WorkDir -ChildPath 'work'
$CargoHome = Join-Path -Path $WorkDir -ChildPath 'cargo-home'
$TargetDir = Join-Path -Path $WorkDir -ChildPath 'target-win'
$DownloadsDir = Join-Path -Path $WorkDir -ChildPath 'downloads'
$ArchiveName = "actions-runner-win-x64-$RunnerVersion.zip"
$ArchivePath = Join-Path -Path $DownloadsDir -ChildPath $ArchiveName
$DownloadUrl = "https://github.com/actions/runner/releases/download/v$RunnerVersion/$ArchiveName"

# 1. Create persistent directories (warm Cargo cache + target dir on D:)
foreach ($dir in @($WorkDir, $RunnerDir, $RunnerWorkDir, $CargoHome, $TargetDir, $DownloadsDir)) {
    if (-not (Test-Path -LiteralPath $dir)) {
        if ($PSCmdlet.ShouldProcess($dir, 'Create directory')) {
            New-Item -ItemType Directory -Path $dir -Force | Out-Null
            Write-Host "[setup] Created directory: $dir"
        }
    }
}

# 2. Detect optional lld-link for faster MSVC linking
$lldLink = Get-Command -Name 'lld-link.exe' -ErrorAction SilentlyContinue
if ($null -ne $lldLink) {
    Write-Host "[setup] Detected lld-link: $($lldLink.Source)"
} else {
    Write-Host '[setup] lld-link not found on PATH; default MSVC link.exe will be used (install LLVM to enable faster links).'
}

# 3. Download and extract GitHub Actions runner binary if not yet present
$ConfigCmd = Join-Path -Path $RunnerDir -ChildPath 'config.cmd'
if (-not (Test-Path -LiteralPath $ConfigCmd)) {
    if (-not (Test-Path -LiteralPath $ArchivePath)) {
        if ($PSCmdlet.ShouldProcess($DownloadUrl, "Download runner archive to $ArchivePath")) {
            Write-Host "[setup] Downloading $DownloadUrl ..."
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -Uri $DownloadUrl -OutFile $ArchivePath -UseBasicParsing
        }
    }

    if ($RunnerSha256 -and (Test-Path -LiteralPath $ArchivePath)) {
        $ActualHash = (Get-FileHash -LiteralPath $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
        $ExpectedHash = $RunnerSha256.Trim().ToLowerInvariant()
        if ($ActualHash -ne $ExpectedHash) {
            throw "Runner archive SHA-256 mismatch: expected=$ExpectedHash actual=$ActualHash"
        }
        Write-Host "[setup] Verified SHA-256: $ActualHash"
    } elseif (-not $RunnerSha256) {
        Write-Warning '[setup] No -RunnerSha256 supplied; verify the archive hash before registering.'
    }

    if ((Test-Path -LiteralPath $ArchivePath) -and $PSCmdlet.ShouldProcess($RunnerDir, 'Extract runner archive')) {
        Write-Host "[setup] Extracting $ArchivePath -> $RunnerDir ..."
        Expand-Archive -LiteralPath $ArchivePath -DestinationPath $RunnerDir -Force
    }
} else {
    Write-Host "[setup] Runner binaries already exist at $RunnerDir"
}

# 4. Configure (register) runner ONLY when -Token is explicitly provided
if ($Token) {
    if (-not (Test-Path -LiteralPath $ConfigCmd)) {
        throw "Expected $ConfigCmd to exist before configuring the runner."
    }
    $cfgArgs = @(
        '--unattended',
        '--replace',
        '--url', $RepoUrl,
        '--token', $Token,
        '--name', $RunnerName,
        '--labels', $Labels,
        '--work', $RunnerWorkDir
    )
    if ($PSCmdlet.ShouldProcess($RepoUrl, "Register runner '$RunnerName' with labels [$Labels]")) {
        Push-Location -LiteralPath $RunnerDir
        try {
            & $ConfigCmd @cfgArgs
            if ($LASTEXITCODE -ne 0) {
                throw "config.cmd exited with code $LASTEXITCODE"
            }
            Write-Host "[setup] Runner '$RunnerName' registered successfully."
        } finally {
            Pop-Location
        }
    }
} else {
    Write-Host '[setup] -Token not provided; skipping runner registration.'
    Write-Host "[setup] To register later, run: .\setup-runner.ps1 -WorkDir `"$WorkDir`" -Token `"<TOKEN>`""
}

# 5. Optional Windows Scheduled Task (auto-start on logon, NOT auto-installed by default)
if ($InstallStartupTask) {
    $StartScript = Join-Path -Path $PSScriptRoot -ChildPath 'start-runner.ps1'
    if (-not (Test-Path -LiteralPath $StartScript)) {
        throw "Start script not found: $StartScript"
    }
    $TaskName = "ReachinCI-Runner-$RunnerName"
    $PwshExe = (Get-Command -Name 'powershell.exe').Source
    $ActionArgs = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Minimized -File `"$StartScript`" -WorkDir `"$WorkDir`""
    if ($PSCmdlet.ShouldProcess($TaskName, 'Register AtLogOn Scheduled Task')) {
        $Action = New-ScheduledTaskAction -Execute $PwshExe -Argument $ActionArgs -WorkingDirectory $RunnerDir
        $Trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
        $Settings = New-ScheduledTaskSettingsSet `
            -AllowStartIfOnBatteries `
            -DontStopIfGoingOnBatteries `
            -StartWhenAvailable `
            -RestartCount 3 `
            -RestartInterval (New-TimeSpan -Minutes 1) `
            -ExecutionTimeLimit ([TimeSpan]::Zero) `
            -Priority 8
        Register-ScheduledTask -TaskName $TaskName -Action $Action -Trigger $Trigger -Settings $Settings -Force | Out-Null
        Write-Host "[setup] Registered Scheduled Task '$TaskName' (AtLogOn, low priority)."
    }
} else {
    Write-Host '[setup] Scheduled Task not installed (pass -InstallStartupTask to enable on-logon auto-start).'
}

Write-Host '[setup] Done. Next step: review settings and start with .\start-runner.ps1'
