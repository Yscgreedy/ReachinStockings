<#
.SYNOPSIS
    Prepares and optionally registers a generic Windows GitHub Actions self-hosted runner
    with persistent Cargo caches, optional lld-link detection, and low-priority startup.

.DESCRIPTION
    Repo-agnostic setup script with zero hardcoded usernames, repository names, or hardware
    constants. Auto-detects -RepoUrl from `git remote get-url origin` when omitted, chooses
    a sensible default -WorkDir on D:\ci-runners\<slug> (or $env:LOCALAPPDATA\ci-runners\<slug>),
    and enables an AtLogOn low-priority Scheduled Task by default (pass -SkipStartupTask to
    opt out).

    Does NOT register a live GitHub runner unless -Token is explicitly supplied.

.PARAMETER RepoUrl
    GitHub repository or organization URL. When omitted, auto-detected from git remote `origin`.

.PARAMETER WorkDir
    Root directory for runner, Cargo cache, and warm target dir.
    Default: D:\ci-runners\<slug> if D:\ exists, else $env:LOCALAPPDATA\ci-runners\<slug>.

.PARAMETER RunnerName
    Name shown in GitHub Actions -> Runners. Default: win-$env:COMPUTERNAME-<slug>

.PARAMETER Labels
    Comma-separated runner labels. Default: self-hosted,windows,x64,local-ci

.PARAMETER TaskName
    Windows Scheduled Task name for AtLogOn auto-start. Default: LocalCIRunner-$RunnerName

.PARAMETER RunnerVersion
    GitHub Actions runner release version to download. Default: 2.339.1

.PARAMETER RunnerSha256
    Optional expected SHA-256 hash for the downloaded runner zip (recommended for pinning).

.PARAMETER Token
    Short-lived GitHub Actions runner registration token. If omitted, config.cmd is skipped.

.PARAMETER SkipStartupTask
    When set, skips registering the Windows Scheduled Task (AtLogOn, low priority).

.PARAMETER InstallGovernorTask
    When set, registers an optional AtLogOn Scheduled Task running host_governor.py watch
    (requires RUNNER_GOVERNOR_TOKEN set in user environment).

.PARAMETER GovernorConfigPath
    Optional path to governor JSON config file used with -InstallGovernorTask.

.PARAMETER GovernorRunnerNames
    Comma-separated runner names managed by the governor task (defaults to -RunnerName).

.PARAMETER GovernorHostLabel
    Optional unique per-host label managed by the governor task (must not be a shared pool label).

.PARAMETER GovernorTokenFile
    Optional path to an ACL-protected file containing the governor PAT (preferred over shared user env).

.PARAMETER AllowUnsafeSingleUserWorkstation
    Explicit opt-in to install both runner and governor under the same Windows user account
    on a personal workstation (NOT isolated for untrusted CI workloads).

.PARAMETER VisibleWindow
    When set, launches the runner and governor in visible console windows instead of silent
    background mode (default: silent via wscript.exe logging to <WorkDir>\logs\).

.EXAMPLE
    .\setup-runner.ps1
    .\setup-runner.ps1 -Token "<REG_TOKEN>" -RunnerSha256 "<SHA256>"
    .\setup-runner.ps1 -RepoUrl https://github.com/acme/demo-repo -Token "<REG_TOKEN>" -SkipStartupTask
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$RepoUrl = '',
    [string]$WorkDir = '',
    [string]$RunnerName = '',
    [string]$Labels = 'self-hosted,windows,x64,local-ci',
    [string]$TaskName = '',
    [string]$RunnerVersion = '2.339.1',
    [string]$RunnerSha256 = '',
    [string]$Token = '',
    [switch]$SkipStartupTask,
    [switch]$InstallGovernorTask,
    [string]$GovernorConfigPath = '',
    [string]$GovernorRunnerNames = '',
    [string]$GovernorHostLabel = '',
    [string]$GovernorTokenFile = '',
    [switch]$AllowUnsafeSingleUserWorkstation,
    [switch]$VisibleWindow
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Resolve-RepoUrlFromGit {
    $raw = (& git remote get-url origin 2>$null | Out-String).Trim()
    if (-not $raw) {
        return ''
    }
    if ($raw -match '^git@github\.com:([^/]+/[^/]+?)(?:\.git)?$') {
        return "https://github.com/$($Matches[1])"
    }
    if ($raw -match '^ssh://git@github\.com/([^/]+/[^/]+?)(?:\.git)?$') {
        return "https://github.com/$($Matches[1])"
    }
    if ($raw -match '^https://github\.com/([^/]+/[^/]+?)(?:\.git)?$') {
        return "https://github.com/$($Matches[1])"
    }
    return $raw -replace '\.git$', ''
}

function Get-RepoSlug([string]$Url) {
    $trimmed = $Url.TrimEnd('/')
    if ($trimmed -match '/([^/]+)$') {
        return ($Matches[1].ToLowerInvariant() -replace '[^a-z0-9._-]', '-')
    }
    return 'default-repo'
}

if (-not $RepoUrl) {
    $RepoUrl = Resolve-RepoUrlFromGit
}
if (-not $RepoUrl) {
    throw 'Could not determine -RepoUrl from `git remote get-url origin`. Pass -RepoUrl explicitly.'
}

$Slug = Get-RepoSlug $RepoUrl
if (-not $WorkDir) {
    if (Test-Path -LiteralPath 'D:\') {
        $WorkDir = Join-Path -Path 'D:\ci-runners' -ChildPath $Slug
    } else {
        $WorkDir = Join-Path -Path $env:LOCALAPPDATA -ChildPath "ci-runners\$Slug"
    }
}
if (-not $RunnerName) {
    $RunnerName = "win-$($env:COMPUTERNAME.ToLowerInvariant())-$Slug"
}
if (-not $TaskName) {
    $TaskName = "LocalCIRunner-$RunnerName"
}

$RunnerDir = Join-Path -Path $WorkDir -ChildPath 'runner'
$RunnerWorkDir = Join-Path -Path $WorkDir -ChildPath 'work'
$CargoHome = Join-Path -Path $WorkDir -ChildPath 'cargo-home'
$TargetDir = Join-Path -Path $WorkDir -ChildPath 'target-win'
$DownloadsDir = Join-Path -Path $WorkDir -ChildPath 'downloads'
$LogsDir = Join-Path -Path $WorkDir -ChildPath 'logs'
$ArchiveName = "actions-runner-win-x64-$RunnerVersion.zip"
$ArchivePath = Join-Path -Path $DownloadsDir -ChildPath $ArchiveName
$DownloadUrl = "https://github.com/actions/runner/releases/download/v$RunnerVersion/$ArchiveName"

Write-Host "[setup] RepoUrl=$RepoUrl"
Write-Host "[setup] WorkDir=$WorkDir"
Write-Host "[setup] RunnerName=$RunnerName"
Write-Host "[setup] Labels=$Labels"

function Assert-TokenFileAcl {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Governor token file does not exist: $Path"
    }
    $acl = Get-Acl -LiteralPath $Path
    $broadIdentities = @(
        'Everyone',
        'BUILTIN\Users',
        'NT AUTHORITY\Authenticated Users',
        'Users'
    )
    foreach ($rule in $acl.Access) {
        if ($rule.AccessControlType -ne 'Allow') { continue }
        $id = $rule.IdentityReference.Value
        foreach ($broad in $broadIdentities) {
            if ($id -ieq $broad) {
                throw "Governor token file '$Path' grants Allow access to broad identity '$id'. Restrict ACL to the dedicated governor account only (icacls `"$Path`" /inheritance:r /grant:r `"%USERDOMAIN%\%USERNAME%:R`")."
            }
        }
    }
}

# Enforce strict credential & execution identity separation BEFORE any download,
# directory creation, or runner registration side effects.
if ($InstallGovernorTask -and (-not $SkipStartupTask) -and (-not $AllowUnsafeSingleUserWorkstation)) {
    throw 'Refusing to install both CI runner and Host Load Governor under the same Windows user account. Run the CI runner under a dedicated non-admin account, and install the governor separately with -SkipStartupTask -InstallGovernorTask -GovernorTokenFile "<ACL-protected-path>". On a personal single-user workstation, pass -AllowUnsafeSingleUserWorkstation explicitly.'
}
if ($InstallGovernorTask -and (-not $GovernorTokenFile) -and (-not $AllowUnsafeSingleUserWorkstation)) {
    throw 'Refusing to install Governor task without -GovernorTokenFile (required for ACL-protected credential storage). Pass -GovernorTokenFile "<path>" or explicitly opt in with -AllowUnsafeSingleUserWorkstation.'
}
if ($GovernorTokenFile) {
    Assert-TokenFileAcl -Path $GovernorTokenFile
}

# 1. Create persistent directories (warm Cargo cache + target dir)
foreach ($dir in @($WorkDir, $RunnerDir, $RunnerWorkDir, $CargoHome, $TargetDir, $DownloadsDir, $LogsDir)) {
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
    Write-Host '[setup] lld-link not found on PATH; default MSVC link.exe will be used.'
}

# 3. Download and extract GitHub Actions runner binary if missing or outdated
$ConfigCmd = Join-Path -Path $RunnerDir -ChildPath 'config.cmd'
$VersionMarker = Join-Path -Path $RunnerDir -ChildPath '.runner-version'
$InstalledVersion = if (Test-Path -LiteralPath $VersionMarker) {
    (Get-Content -LiteralPath $VersionMarker -Raw).Trim()
} else {
    ''
}
$NeedsExtract = (-not (Test-Path -LiteralPath $ConfigCmd)) -or ($InstalledVersion -ne $RunnerVersion)

$EffectiveSha256 = $RunnerSha256.Trim().ToLowerInvariant()
if (-not $EffectiveSha256 -and $RunnerVersion -eq '2.339.1') {
    $EffectiveSha256 = 'f9db00513c1fd98332b2a58c3a4ddc9598074e90f729f465c71a3057048ec54d'
}

if ($NeedsExtract) {
    $PartPath = "$ArchivePath.part"
    if ((Test-Path -LiteralPath $ArchivePath) -and $EffectiveSha256) {
        $CachedHash = (Get-FileHash -LiteralPath $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($CachedHash -ne $EffectiveSha256) {
            Write-Warning "[setup] Cached archive SHA-256 mismatch (likely truncated prior download); removing $ArchivePath"
            Remove-Item -LiteralPath $ArchivePath -Force
        }
    }

    if (-not (Test-Path -LiteralPath $ArchivePath)) {
        if ($PSCmdlet.ShouldProcess($DownloadUrl, "Download runner archive to $ArchivePath")) {
            Write-Host "[setup] Downloading $DownloadUrl ..."
            $curlExe = Get-Command -Name 'curl.exe' -ErrorAction SilentlyContinue
            if ($null -ne $curlExe) {
                & $curlExe.Source -fL --retry 3 --retry-delay 2 -C - -o $PartPath $DownloadUrl
                if ($LASTEXITCODE -ne 0) {
                    throw "curl.exe failed with exit code $LASTEXITCODE while downloading $DownloadUrl"
                }
            } else {
                $prevProgress = $ProgressPreference
                $ProgressPreference = 'SilentlyContinue'
                try {
                    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
                    Invoke-WebRequest -Uri $DownloadUrl -OutFile $PartPath -UseBasicParsing
                } finally {
                    $ProgressPreference = $prevProgress
                }
            }

            if ($EffectiveSha256) {
                $ActualHash = (Get-FileHash -LiteralPath $PartPath -Algorithm SHA256).Hash.ToLowerInvariant()
                if ($ActualHash -ne $EffectiveSha256) {
                    Remove-Item -LiteralPath $PartPath -Force -ErrorAction SilentlyContinue
                    throw "Runner archive SHA-256 mismatch: expected=$EffectiveSha256 actual=$ActualHash"
                }
                Write-Host "[setup] Verified SHA-256: $ActualHash"
            } else {
                Write-Warning '[setup] No -RunnerSha256 supplied; verify the archive hash before registering.'
            }

            Move-Item -LiteralPath $PartPath -Destination $ArchivePath -Force
        }
    } elseif ($EffectiveSha256) {
        Write-Host "[setup] Verified cached SHA-256: $EffectiveSha256"
    } else {
        Write-Warning '[setup] No -RunnerSha256 supplied; verify the archive hash before registering.'
    }

    if ((Test-Path -LiteralPath $ArchivePath) -and $PSCmdlet.ShouldProcess($RunnerDir, "Extract runner $RunnerVersion archive")) {
        if (Test-Path -LiteralPath $ConfigCmd) {
            Write-Host "[setup] Replacing runner version '$InstalledVersion' with '$RunnerVersion' in $RunnerDir ..."
            $KeepNames = @('.runner', '.credentials', '.credentials_rsaparams')
            Get-ChildItem -LiteralPath $RunnerDir -Force | Where-Object { $KeepNames -notcontains $_.Name } | ForEach-Object {
                Remove-Item -LiteralPath $_.FullName -Recurse -Force
            }
        }
        Write-Host "[setup] Extracting $ArchivePath -> $RunnerDir ..."
        Expand-Archive -LiteralPath $ArchivePath -DestinationPath $RunnerDir -Force
        Set-Content -LiteralPath $VersionMarker -Value $RunnerVersion -NoNewline -Encoding ASCII
    }
} else {
    Write-Host "[setup] Runner $RunnerVersion already exists at $RunnerDir"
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
    Write-Host "[setup] To register later, run: .\setup-runner.ps1 -RepoUrl `"$RepoUrl`" -WorkDir `"$WorkDir`" -Token `"<TOKEN>`""
}

function Register-LogonTask {
    param(
        [string]$Name,
        [string]$Execute,
        [string]$Arguments,
        [string]$WorkingDirectory
    )
    $CurrentUser = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
    if (-not $CurrentUser) {
        $CurrentUser = "$env:USERDOMAIN\$env:USERNAME"
    }
    $Action = New-ScheduledTaskAction -Execute $Execute -Argument $Arguments -WorkingDirectory $WorkingDirectory
    $Trigger = New-ScheduledTaskTrigger -AtLogOn -User $CurrentUser
    $Principal = New-ScheduledTaskPrincipal -UserId $CurrentUser -LogonType Interactive -RunLevel Limited
    $Settings = New-ScheduledTaskSettingsSet `
        -AllowStartIfOnBatteries `
        -DontStopIfGoingOnBatteries `
        -StartWhenAvailable `
        -RestartCount 3 `
        -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit ([TimeSpan]::Zero) `
        -Priority 8
    try {
        Register-ScheduledTask -TaskName $Name -Action $Action -Trigger $Trigger -Settings $Settings -Principal $Principal -Force -ErrorAction Stop | Out-Null
        Write-Host "[setup] Registered Scheduled Task '$Name' (AtLogOn, user=$CurrentUser, low priority)."
    } catch {
        $errMsg = $_.Exception.Message
        if ($errMsg -match '拒绝访问|Access is denied|0x80070005') {
            $StartupDir = [Environment]::GetFolderPath('Startup')
            $SafeName = ($Name -replace '[^A-Za-z0-9._-]', '-')
            $LauncherPath = Join-Path -Path $StartupDir -ChildPath "$SafeName.cmd"
            $CmdBody = @(
                '@echo off'
                "cd /d `"$WorkingDirectory`""
                "start `"$Name`" /min /low `"$Execute`" $Arguments"
            ) -join "`r`n"
            Set-Content -LiteralPath $LauncherPath -Value $CmdBody -Encoding ASCII
            Write-Warning "[setup] Task Scheduler denied access without elevation; wrote Startup-folder launcher instead: $LauncherPath"
        } else {
            throw
        }
    }
}

function Resolve-Python3Executable {
    foreach ($cmdName in @('python.exe', 'python3.exe')) {
        $cmd = Get-Command -Name $cmdName -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -ne $cmd -and $cmd.Source -and $cmd.Source -notlike '*\WindowsApps\*') {
            return $cmd.Source
        }
    }
    $pyLauncher = Get-Command -Name 'py.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $pyLauncher) {
        $resolved = (& $pyLauncher.Source -3 -c "import sys; print(sys.executable)" 2>$null | Out-String).Trim()
        if ($resolved -and (Test-Path -LiteralPath $resolved)) {
            return $resolved
        }
    }
    $candidates = @('C:\Python313\python.exe', 'C:\Python312\python.exe', 'C:\Python311\python.exe')
    $localPrograms = Join-Path -Path $env:LOCALAPPDATA -ChildPath 'Programs\Python'
    if (Test-Path -LiteralPath $localPrograms) {
        $found = Get-ChildItem -LiteralPath $localPrograms -Directory -Filter 'Python3*' -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path -Path $_.FullName -ChildPath 'python.exe' }
        $candidates += $found
    }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) {
            return $candidate
        }
    }
    return ''
}

function Write-HiddenLauncherVbs {
    param(
        [string]$VbsPath,
        [string]$CommandLine,
        [string]$LogPath
    )
    $FullCmd = "cmd.exe /d /c `"$CommandLine >> `"$LogPath`" 2>&1`""
    $Escaped = $FullCmd.Replace('"', '""')
    $VbsContent = @(
        'Set sh = CreateObject("WScript.Shell")'
        "rc = sh.Run(`"$Escaped`", 0, True)"
        'WScript.Quit rc'
    ) -join "`r`n"
    Set-Content -LiteralPath $VbsPath -Value $VbsContent -Encoding ASCII
}

# 5. Windows Scheduled Task (enabled by default; pass -SkipStartupTask to opt out)
if (-not $SkipStartupTask) {
    $StartScript = Join-Path -Path $PSScriptRoot -ChildPath 'start-runner.ps1'
    if (-not (Test-Path -LiteralPath $StartScript)) {
        throw "Start script not found: $StartScript"
    }
    $PwshExe = (Get-Command -Name 'powershell.exe').Source
    $RunnerLog = Join-Path -Path $LogsDir -ChildPath 'runner.log'
    $ExtraStartArgs = ''
    if ($AllowUnsafeSingleUserWorkstation) {
        $ExtraStartArgs = ' -AllowSharedUserGovernorToken'
    }
    if ($PSCmdlet.ShouldProcess($TaskName, 'Register AtLogOn Scheduled Task')) {
        if ($VisibleWindow) {
            $ActionArgs = "-NoProfile -ExecutionPolicy Bypass -File `"$StartScript`" -WorkDir `"$WorkDir`"$ExtraStartArgs"
            Register-LogonTask -Name $TaskName -Execute $PwshExe -Arguments $ActionArgs -WorkingDirectory $RunnerDir
        } else {
            $WscriptExe = (Get-Command -Name 'wscript.exe').Source
            $VbsPath = Join-Path -Path $WorkDir -ChildPath 'launch-runner.vbs'
            $CmdLine = "`"$PwshExe`" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$StartScript`" -WorkDir `"$WorkDir`"$ExtraStartArgs"
            Write-HiddenLauncherVbs -VbsPath $VbsPath -CommandLine $CmdLine -LogPath $RunnerLog
            Register-LogonTask -Name $TaskName -Execute $WscriptExe -Arguments "//B //Nologo `"$VbsPath`"" -WorkingDirectory $RunnerDir
            Write-Host "[setup] Runner runs silently (log: $RunnerLog)."
        }
    }
} else {
    Write-Host '[setup] Scheduled Task skipped (-SkipStartupTask was specified).'
}

# 6. Optional Host Load Governor Scheduled Task (opt-in via -InstallGovernorTask)
if ($InstallGovernorTask) {
    $GovScript = Join-Path -Path $PSScriptRoot -ChildPath '..\host_governor.py'
    $GovScript = (Resolve-Path -LiteralPath $GovScript).Path
    $PyExe = Resolve-Python3Executable
    if (-not $PyExe) {
        throw 'Could not locate a Python 3 executable for host_governor.py (install Python 3 or add it to PATH).'
    }
    $GovArgs = "`"$GovScript`" watch --repository `"$($RepoUrl -replace '^https://github\.com/', '')`""
    if ($GovernorHostLabel) {
        $GovArgs += " --host-label `"$GovernorHostLabel`""
    } else {
        $EffectiveGovRunners = if ($GovernorRunnerNames) { $GovernorRunnerNames } else { $RunnerName }
        $GovArgs += " --runner-names `"$EffectiveGovRunners`""
    }
    if ($GovernorTokenFile) {
        $GovArgs += " --token-file `"$GovernorTokenFile`""
    }
    if ($GovernorConfigPath) {
        $GovArgs += " --config `"$GovernorConfigPath`""
    }
    if (-not $SkipStartupTask) {
        Write-Warning '[setup] SECURITY: Installing both runner and governor under the same Windows user does not isolate CI jobs from user-scoped admin credentials. For production isolation, run jobs under a dedicated non-admin account and store the governor PAT under a separate identity or ACL-protected --token-file.'
    }
    $GovTaskName = "LocalCIGovernor-$Slug"
    $GovLog = Join-Path -Path $LogsDir -ChildPath 'governor.log'
    $GovWorkDir = Split-Path -Parent $GovScript
    if ($PSCmdlet.ShouldProcess($GovTaskName, 'Register AtLogOn Host Load Governor Task')) {
        if ($VisibleWindow) {
            Register-LogonTask -Name $GovTaskName -Execute $PyExe -Arguments $GovArgs -WorkingDirectory $GovWorkDir
        } else {
            $WscriptExe = (Get-Command -Name 'wscript.exe').Source
            $GovVbsPath = Join-Path -Path $WorkDir -ChildPath 'launch-governor.vbs'
            $GovCmdLine = "set PYTHONUNBUFFERED=1 && `"$PyExe`" $GovArgs"
            Write-HiddenLauncherVbs -VbsPath $GovVbsPath -CommandLine $GovCmdLine -LogPath $GovLog
            Register-LogonTask -Name $GovTaskName -Execute $WscriptExe -Arguments "//B //Nologo `"$GovVbsPath`"" -WorkingDirectory $GovWorkDir
            Write-Host "[setup] Governor runs silently (log: $GovLog)."
        }
        $TokenHint = if ($GovernorTokenFile) { "token-file: $GovernorTokenFile" } else { 'expects RUNNER_GOVERNOR_TOKEN in dedicated governor env' }
        Write-Host "[setup] Governor configured with Python: $PyExe ($TokenHint)."
    }
}

Write-Host '[setup] Done. Next step: review settings and start with .\start-runner.ps1'
