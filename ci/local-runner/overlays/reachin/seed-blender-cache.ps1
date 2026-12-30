<#
.SYNOPSIS
    Seeds the local Docker named volume with the exact locked Blender 5.3 archive carrier
    so the unprivileged Linux self-hosted runner can verify and extract Blender without
    mounting the Docker socket or re-pulling from GHCR on every job.

.DESCRIPTION
    ReachinStockings overlay helper. Runs ONCE on the Windows host using host Docker Desktop
    and `gh auth token` (or an explicit -GhcrToken). Reads ci/blender/carrier.lock.json,
    pulls the exact pinned sha256 manifest digest using a temporary DOCKER_CONFIG, copies
    matched-ref.txt, labels.json, and carrier/ into <VolumeName>/<digest>/, and cleans up
    temporary auth credentials and containers immediately.

    Downstream `ci/blender/consume.py install` inside the runner still executes 100%
    of SHA-256, archive size, OCI labels, receipt, license inventory, and version checks.

.PARAMETER LockPath
    Path to carrier.lock.json. Default: <repo>\ci\blender\carrier.lock.json

.PARAMETER ReleaseLockPath
    Path to release-5.3.0-linux-x64.json for full archive name/SHA-256 verification.
    Default: <repo>\ci\blender\release-5.3.0-linux-x64.json

.PARAMETER VolumeName
    Docker named volume mounted read-only at /cache/blender-carrier in the runner container.
    Default: linux-docker_reachin-blender-carrier-cache

.PARAMETER GhcrToken
    Optional GHCR read token. When omitted, uses `gh auth token`.

.PARAMETER GhcrUser
    Optional GitHub username for GHCR login. When omitted, uses `gh api user --jq .login`.

.PARAMETER HelperImage
    Lightweight Linux image containing sh, sha256sum, and python3 for strict JSON verification.
    Default: python:3.12-alpine

.PARAMETER Repair
    Explicit maintenance-window switch allowing replacement of a corrupted existing entry
    for the same digest. Without -Repair, valid entries are a strict no-op and corrupted
    entries refuse live replacement.
#>
[CmdletBinding()]
param(
    [string]$LockPath = (Join-Path -Path $PSScriptRoot -ChildPath '..\..\..\blender\carrier.lock.json'),
    [string]$ReleaseLockPath = (Join-Path -Path $PSScriptRoot -ChildPath '..\..\..\blender\release-5.3.0-linux-x64.json'),
    [string]$VolumeName = 'linux-docker_reachin-blender-carrier-cache',
    [string]$GhcrToken = '',
    [string]$GhcrUser = '',
    [string]$HelperImage = 'python:3.12-alpine',
    [switch]$Repair
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ResolvedLock = (Resolve-Path -LiteralPath $LockPath).Path
$Lock = Get-Content -LiteralPath $ResolvedLock -Raw | ConvertFrom-Json
if (-not $Lock.enabled) {
    throw "Carrier lock is not enabled in $ResolvedLock"
}
$ResolvedRelease = (Resolve-Path -LiteralPath $ReleaseLockPath).Path
$Release = Get-Content -LiteralPath $ResolvedRelease -Raw | ConvertFrom-Json
if ([string]$Release.version -ne [string]$Lock.version) {
    throw "Release version mismatch: release=$($Release.version) lock=$($Lock.version)"
}
$ArchiveName = [string]$Release.archive
$ArchiveSha256 = [string]$Release.archive_sha256
if (-not $ArchiveName -or $ArchiveSha256 -ne [string]$Lock.archive_sha256) {
    throw "Release archive/SHA-256 mismatch against carrier lock in $ResolvedRelease"
}
if ($ArchiveSha256 -notmatch '^[a-f0-9]{64}$') {
    throw "Unexpected archive_sha256 format: $ArchiveSha256"
}
$PublishScriptPath = (Resolve-Path -LiteralPath (Join-Path -Path $PSScriptRoot -ChildPath 'publish-cache-entry.sh')).Path
$Image = [string]$Lock.image
$ManifestDigest = [string]$Lock.manifest_digest
if ($ManifestDigest -notmatch '^sha256:([a-f0-9]{64})$') {
    throw "Unexpected manifest_digest format in lock file: $ManifestDigest"
}
$DigestHex = $Matches[1]
$Ref = "$Image@$ManifestDigest"
if ($Ref -notmatch '^ghcr\.io/yscgreedy/reachinstockings-blender-carrier@sha256:[a-f0-9]{64}$') {
    throw "Ref failed strict allowlist regex: $Ref"
}

Write-Host "[seed] Target ref: $Ref"
Write-Host "[seed] Target Docker volume: $VolumeName -> /$DigestHex/"

docker volume create $VolumeName | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw "Failed to create/ensure Docker volume $VolumeName"
}

$BaseTemp = if ($env:LOCALAPPDATA) { Join-Path -Path $env:LOCALAPPDATA -ChildPath 'Temp' } else { [System.IO.Path]::GetTempPath() }
if (-not (Test-Path -LiteralPath $BaseTemp)) {
    New-Item -ItemType Directory -Path $BaseTemp -Force | Out-Null
}
$RunId = [Guid]::NewGuid().ToString('N')
$TempRoot = Join-Path -Path $BaseTemp -ChildPath ("reachin-blender-seed-" + $RunId)
$DockerConfigDir = Join-Path -Path $TempRoot -ChildPath 'docker-config'
$StageDir = Join-Path -Path $TempRoot -ChildPath 'stage'
$VolumeStaging = "/cache/.staging-$DigestHex-$RunId"
New-Item -ItemType Directory -Path $DockerConfigDir, $StageDir -Force | Out-Null

$OldDockerConfig = $env:DOCKER_CONFIG
$PullCid = ''
$CopyCid = ''

try {
    # Skip GHCR login/pull when the exact immutable digest is already present locally
    $ExistingDigests = @(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' $Ref 2>$null)
    $AlreadyLocal = ($LASTEXITCODE -eq 0) -and (@($ExistingDigests | Where-Object { $_.Trim() -eq $Ref }).Count -eq 1)

    if ($AlreadyLocal) {
        Write-Host '[seed] Exact immutable image already present locally; skipping docker pull.'
    } else {
        if (-not $GhcrToken) {
            $GhcrToken = (& gh auth token 2>$null | Out-String).Trim()
            if (-not $GhcrToken) {
                throw 'Could not obtain GHCR token via `gh auth token`. Pass -GhcrToken or sign in with `gh auth login`.'
            }
        }
        if (-not $GhcrUser) {
            $GhcrUser = (& gh api user --jq '.login' 2>$null | Out-String).Trim()
            if (-not $GhcrUser) {
                $GhcrUser = 'x-access-token'
            }
        }

        $env:DOCKER_CONFIG = $DockerConfigDir
        $GhcrToken | docker login ghcr.io -u $GhcrUser --password-stdin | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw 'docker login ghcr.io failed'
        }
        $GhcrToken = ''

        docker pull --platform linux/amd64 $Ref
        if ($LASTEXITCODE -ne 0) {
            throw "docker pull failed for $Ref"
        }

        docker logout ghcr.io *> $null
        if (Test-Path -LiteralPath $DockerConfigDir) {
            Remove-Item -LiteralPath $DockerConfigDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        $env:DOCKER_CONFIG = $OldDockerConfig
    }

    $RepoDigests = @(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' $Ref)
    $Matched = @($RepoDigests | Where-Object { $_.Trim() -eq $Ref })
    if ($Matched.Count -ne 1) {
        throw "Expected exactly one RepoDigest matching $Ref, found $($Matched.Count)"
    }
    [System.IO.File]::WriteAllText((Join-Path -Path $StageDir -ChildPath 'matched-ref.txt'), "$Ref`n", [System.Text.UTF8Encoding]::new($false))

    $LabelsJson = docker image inspect --format '{{json .Config.Labels}}' $Ref
    if ($LASTEXITCODE -ne 0) {
        throw "docker image inspect labels failed for $Ref"
    }
    [System.IO.File]::WriteAllText((Join-Path -Path $StageDir -ChildPath 'labels.json'), "$LabelsJson`n", [System.Text.UTF8Encoding]::new($false))

    docker image inspect $HelperImage *> $null
    if ($LASTEXITCODE -ne 0) {
        docker pull $HelperImage | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to pull helper image $HelperImage"
        }
    }

    $PublishLfPath = Join-Path -Path $TempRoot -ChildPath 'publish-cache-entry.sh'
    $PublishLfBody = [System.IO.File]::ReadAllText($PublishScriptPath).Replace("`r`n", "`n")
    [System.IO.File]::WriteAllText($PublishLfPath, $PublishLfBody, [System.Text.UTF8Encoding]::new($false))

    $PullCid = (docker create $Ref /never-run).Trim()
    if ($LASTEXITCODE -ne 0 -or -not $PullCid) {
        throw "docker create failed for $Ref"
    }
    $CopyCid = (docker create -v "${VolumeName}:/cache" $HelperImage /bin/sh -c "mkdir -p '$VolumeStaging/carrier'").Trim()
    if ($LASTEXITCODE -ne 0 -or -not $CopyCid) {
        throw 'Failed to create helper container for volume staging'
    }
    docker start -a $CopyCid | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to prepare same-volume staging directory'
    }

    # Copy metadata files into same-volume staging (never touching existing verified entry)
    docker cp "$StageDir/." "${CopyCid}:$VolumeStaging/"
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to copy metadata files into staging directory'
    }

    # Stream /carrier/. directly container-to-container via cmd.exe binary pipe
    # (avoids Windows NTFS ACL issues on C:\WINDOWS\TEMP and avoids PowerShell text-pipe corruption)
    Write-Host "[seed] Streaming /carrier/. into same-volume staging ($VolumeStaging) ..."
    & cmd.exe /d /c "docker cp ${PullCid}:/carrier/. - | docker cp - ${CopyCid}:$VolumeStaging/carrier"
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to stream /carrier/. into staging directory'
    }

    docker rm $PullCid | Out-Null
    $PullCid = ''
    docker rm $CopyCid | Out-Null
    $CopyCid = ''

    # Verify full archive SHA-256 + metadata and publish atomically (strict no-op if already valid)
    $RepairArgs = @()
    if ($Repair) { $RepairArgs += '--repair' }
    docker run --rm -v "${VolumeName}:/cache" -v "${PublishLfPath}:/tmp/publish-cache-entry.sh:ro" $HelperImage /bin/sh /tmp/publish-cache-entry.sh @RepairArgs /cache $DigestHex $Ref $VolumeStaging $ArchiveName $ArchiveSha256
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to verify and atomically publish staged cache entry'
    }

    Write-Host "[seed] Successfully verified and published $VolumeName/$DigestHex/"
    Write-Host '[seed] Remember: downstream ci/blender/consume.py install still verifies full SHA-256, labels, receipt, and licenses.'
} finally {
    if ($PullCid) { docker rm $PullCid *> $null }
    if ($CopyCid) { docker rm $CopyCid *> $null }
    # Always remove abandoned same-volume staging dir without touching the verified cache entry
    docker run --rm -v "${VolumeName}:/cache" $HelperImage /bin/sh -c "rm -rf '$VolumeStaging'" *> $null
    if (Test-Path -LiteralPath $DockerConfigDir) {
        $env:DOCKER_CONFIG = $DockerConfigDir
        docker logout ghcr.io *> $null
        Remove-Item -LiteralPath $DockerConfigDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    $env:DOCKER_CONFIG = $OldDockerConfig
    if (Test-Path -LiteralPath $TempRoot) {
        Remove-Item -LiteralPath $TempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
