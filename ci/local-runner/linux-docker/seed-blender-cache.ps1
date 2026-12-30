<#
.SYNOPSIS
    Seeds the local Docker named volume with the exact locked Blender 5.3 archive carrier
    so the unprivileged Linux self-hosted runner can verify and extract Blender without
    mounting the Docker socket or re-pulling from GHCR on every job.

.DESCRIPTION
    Runs ONCE on the Windows host using host Docker Desktop and `gh auth token` (or an
    explicit -GhcrToken). Reads ci/blender/carrier.lock.json, pulls the exact pinned
    sha256 manifest digest using a freshly allocated temporary DOCKER_CONFIG, copies
    matched-ref.txt, labels.json, and carrier/ into <VolumeName>/<digest>/, and cleans
    up temporary auth credentials and containers immediately.

    Downstream `ci/blender/consume.py install` inside the runner still executes 100%
    of SHA-256, archive size, OCI labels, receipt, license inventory, and version checks.

.PARAMETER LockPath
    Path to carrier.lock.json. Default: <repo>\ci\blender\carrier.lock.json

.PARAMETER VolumeName
    Docker named volume mounted read-only at /cache/blender-carrier in the runner container.
    Default: linux-docker_reachin-blender-carrier-cache

.PARAMETER GhcrToken
    Optional GHCR read token. When omitted, uses `gh auth token`.

.PARAMETER GhcrUser
    Optional GitHub username for GHCR login. When omitted, uses `gh api user --jq .login`.

.PARAMETER HelperImage
    Lightweight Linux image used to copy staged bytes into the named volume.
    Default: alpine:3.20

.EXAMPLE
    .\ci\local-runner\linux-docker\seed-blender-cache.ps1
    .\ci\local-runner\linux-docker\seed-blender-cache.ps1 -VolumeName linux-docker_reachin-blender-carrier-cache
#>
[CmdletBinding()]
param(
    [string]$LockPath = (Join-Path -Path $PSScriptRoot -ChildPath '..\..\blender\carrier.lock.json'),
    [string]$VolumeName = 'linux-docker_reachin-blender-carrier-cache',
    [string]$GhcrToken = '',
    [string]$GhcrUser = '',
    [string]$HelperImage = 'alpine:3.20'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ResolvedLock = (Resolve-Path -LiteralPath $LockPath).Path
$Lock = Get-Content -LiteralPath $ResolvedLock -Raw | ConvertFrom-Json
if (-not $Lock.enabled) {
    throw "Carrier lock is not enabled in $ResolvedLock"
}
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

Write-Host "[seed] Target ref: $Ref"
Write-Host "[seed] Target Docker volume: $VolumeName -> /$DigestHex/"

# Ensure Docker volume exists
docker volume create $VolumeName | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw "Failed to create/ensure Docker volume $VolumeName"
}

$TempRoot = Join-Path -Path ([System.IO.Path]::GetTempPath()) -ChildPath ("reachin-blender-seed-" + [Guid]::NewGuid().ToString('N'))
$DockerConfigDir = Join-Path -Path $TempRoot -ChildPath 'docker-config'
$StageDir = Join-Path -Path $TempRoot -ChildPath 'stage'
$CarrierDir = Join-Path -Path $StageDir -ChildPath 'carrier'
New-Item -ItemType Directory -Path $DockerConfigDir, $CarrierDir -Force | Out-Null

$OldDockerConfig = $env:DOCKER_CONFIG
$PullCid = ''
$CopyCid = ''

try {
    # 1. Pull exact locked digest with isolated temporary Docker config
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
        Remove-Item -LiteralPath $DockerConfigDir -Recurse -Force
    }
    $env:DOCKER_CONFIG = $OldDockerConfig

    # 2. Read matched-ref.txt, labels.json, and /carrier/. from a stopped container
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

    $PullCid = (docker create $Ref /never-run).Trim()
    if ($LASTEXITCODE -ne 0 -or -not $PullCid) {
        throw "docker create failed for $Ref"
    }
    docker cp "${PullCid}:/carrier/." $CarrierDir
    if ($LASTEXITCODE -ne 0) {
        throw 'docker cp /carrier/. failed'
    }
    docker rm $PullCid | Out-Null
    $PullCid = ''

    # 3. Copy staged files into Docker named volume at /<digest>/ (readable by UID 1001)
    docker pull $HelperImage | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to pull helper image $HelperImage"
    }
    $CopyCid = (docker create -v "${VolumeName}:/cache" $HelperImage /bin/sh -c "mkdir -p /cache/$DigestHex/carrier && rm -rf /cache/$DigestHex/carrier/*").Trim()
    if ($LASTEXITCODE -ne 0 -or -not $CopyCid) {
        throw 'Failed to create helper container for volume seeding'
    }
    docker start -a $CopyCid | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to prepare cache entry directory inside volume'
    }
    docker cp "$StageDir/." "${CopyCid}:/cache/$DigestHex/"
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to copy staged carrier files into volume'
    }
    docker rm $CopyCid | Out-Null
    $CopyCid = ''

    docker run --rm -v "${VolumeName}:/cache" $HelperImage /bin/sh -c "chmod -R a+rX /cache/$DigestHex && ls -la /cache/$DigestHex"
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to verify permissions on seeded cache entry'
    }

    Write-Host "[seed] Successfully seeded $VolumeName/$DigestHex/"
    Write-Host '[seed] Remember: downstream ci/blender/consume.py install still verifies full SHA-256, labels, receipt, and licenses.'
} finally {
    if ($PullCid) { docker rm $PullCid *> $null }
    if ($CopyCid) { docker rm $CopyCid *> $null }
    if (Test-Path -LiteralPath $DockerConfigDir) {
        $env:DOCKER_CONFIG = $DockerConfigDir
        docker logout ghcr.io *> $null
        Remove-Item -LiteralPath $DockerConfigDir -Recurse -Force
    }
    $env:DOCKER_CONFIG = $OldDockerConfig
    if (Test-Path -LiteralPath $TempRoot) {
        Remove-Item -LiteralPath $TempRoot -Recurse -Force
    }
}
