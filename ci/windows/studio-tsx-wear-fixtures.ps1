param(
    [Parameter(Mandatory)][ValidateSet('Stage','Verify','Compare')][string]$Mode,
    [Parameter(Mandatory)][string]$Root
)
$ErrorActionPreference = 'Stop'
$Root = [IO.Path]::GetFullPath($Root)
$manifestPath = Join-Path $Root 'manifest.json'
function Normalize-RelativePath([string]$Path) {
    return $Path.Replace([char]92, [char]47)
}
function Is-InputPath([string]$Relative, [string]$ReceiptMode) {
    return ($Relative -cne 'manifest.json' -and -not
        ($ReceiptMode -ceq 'Compare' -and
         ($Relative -cmatch '^(left|right)/tsx-[0-4]\.json$' -or
          $Relative -ceq 'right/tsx-snapshot.json')))
}
# Exercise the actual inventory filter with Windows separators even when this
# script is run on a non-Windows host. Verify must not hide existing outputs.
foreach ($example in @('left/tsx-0.json','right/tsx-4.json','right/tsx-snapshot.json')) {
    $windows = $example.Replace([char]47, [char]92)
    $relative = Normalize-RelativePath $windows
    if ($relative -cne $example -or (Is-InputPath $relative 'Compare') -or
        -not (Is-InputPath $relative 'Verify')) {
        throw "Windows output path normalization/filter regression: $example"
    }
}
if (-not (Is-InputPath (Normalize-RelativePath ('left' + [char]92 + 'cli-0.json')) 'Compare') -or
    -not (Is-InputPath 'right/tsx-5.json' 'Compare') -or (Is-InputPath 'manifest.json' 'Verify')) {
    throw 'Fixture input filter regression'
}
function InputRecords {
    @(
        Get-ChildItem -LiteralPath $Root -File -Recurse -Force | ForEach-Object {
            $relative = Normalize-RelativePath ([IO.Path]::GetRelativePath($Root, $_.FullName))
            if (-not (Is-InputPath $relative $Mode)) { return }
            [ordered]@{ path = $relative; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
        } | Sort-Object { $_.path }
    )
}
foreach ($key in @('GITHUB_SHA','GITHUB_RUN_ID','GITHUB_RUN_ATTEMPT')) {
    if (-not [Environment]::GetEnvironmentVariable($key)) { throw "Missing receipt field $key" }
}
if ($Mode -ceq 'Stage') {
    if (Test-Path -LiteralPath $Root) { throw 'Fixture staging path must be fresh' }
    New-Item -ItemType Directory -Path $Root | Out-Null
    foreach ($side in @('left','right')) {
        $source = [Environment]::GetEnvironmentVariable("REACHIN_WEAR_$($side.ToUpperInvariant())")
        if (-not $source) { throw "Missing actual fixture: $side" }
        $dest = Join-Path $Root $side
        New-Item -ItemType Directory -Path $dest | Out-Null
        Copy-Item -LiteralPath (Join-Path $source 'knee-high-400') -Destination $dest -Recurse -Force
        foreach ($name in @('fit-request.json','wear-state-request.json') + @(0..4 | ForEach-Object { "cli-$_.json" })) {
            Copy-Item -LiteralPath (Join-Path $source $name) -Destination $dest
        }
        if (@(Get-ChildItem -LiteralPath (Join-Path $dest 'knee-high-400') -File -Recurse -Force).Count -eq 0) {
            throw "Empty package: $side"
        }
    }
    [ordered]@{
        schema = 1; sha = $env:GITHUB_SHA; run_id = $env:GITHUB_RUN_ID
        run_attempt = $env:GITHUB_RUN_ATTEMPT; files = @(InputRecords)
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $manifestPath -Encoding utf8
    Write-Host 'Staged actual CLI packages and reports for this checkout and run attempt.'
    return
}
$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
if ($manifest.schema -ne 1 -or $manifest.sha -cne $env:GITHUB_SHA -or
    $manifest.run_id -cne $env:GITHUB_RUN_ID -or $manifest.run_attempt -cne $env:GITHUB_RUN_ATTEMPT) {
    throw 'Wrong fixture provenance'
}
$actual = @(InputRecords)
$declared = @($manifest.files)
if ($actual.Count -ne $declared.Count -or $actual.Count -lt 16) { throw 'Fixture inventory mismatch' }
for ($i = 0; $i -lt $actual.Count; $i++) {
    if ($actual[$i].path -cne $declared[$i].path -or $actual[$i].sha256 -cne $declared[$i].sha256) {
        throw "Fixture bytes changed: $($actual[$i].path)"
    }
}
if ($Mode -ceq 'Verify') {
    Write-Host "Verified $($actual.Count) same-attempt fixture inputs"
    return
}
$count = 0
foreach ($side in @('left','right')) {
    foreach ($step in 0..4) {
        $cli = Join-Path $Root "$side/cli-$step.json"
        $tsx = Join-Path $Root "$side/tsx-$step.json"
        if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($cli)) -cne
            [Convert]::ToBase64String([IO.File]::ReadAllBytes($tsx))) {
            throw "Mounted TSX report differs from CLI: $side step=$step"
        }
        $count++
        Write-Host "TSX wear byte parity $side step=$step sha256=$((Get-FileHash -LiteralPath $tsx).Hash)"
    }
}
if ($count -ne 10 -or -not (Test-Path -LiteralPath (Join-Path $Root 'right/tsx-snapshot.json') -PathType Leaf)) {
    throw 'Missing mounted report or snapshot'
}
Write-Host 'Mounted TSX report byte parity: 10/10; original fixture bytes unchanged.'
