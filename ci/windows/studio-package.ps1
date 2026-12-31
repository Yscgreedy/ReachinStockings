param(
    [ValidateSet('Launch','BuildOnly','Dev','ReleaseDev','SelfTest')][string]$Mode = 'BuildOnly',
    [ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9-]{0,63}$')][string]$OutputName
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$StudioName = 'ReachinStockings Studio'
$StudioId = 'com.reachinstockings.studio'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))

function New-FreshDirectory([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        throw "Package destination already exists; choose a fresh name: $Path"
    }
    New-Item -ItemType Directory -Path $Path -ErrorAction Stop | Out-Null
}
function Get-RequiredFile([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Required package file missing: $Path"
    }
    $file = Get-Item -LiteralPath $Path -Force
    if ($file.Length -le 0 -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Empty or redirected package file: $Path"
    }
    return $file
}
function Assert-WindowsExe([string]$Path) {
    $file = Get-RequiredFile $Path
    $stream = [IO.File]::OpenRead($file.FullName)
    $reader = [IO.BinaryReader]::new($stream)
    try {
        if ($stream.Length -lt 88 -or $reader.ReadUInt16() -ne 0x5a4d) {
            throw 'Expected DOS executable header (MZ)'
        }
        $stream.Position = 0x3c
        $peOffset = $reader.ReadUInt32()
        if ($peOffset -lt 64 -or [long]$peOffset + 26 -gt $stream.Length) {
            throw 'Invalid PE header offset'
        }
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x00004550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'Expected x86-64 Windows PE signature'
        }
        $stream.Position = [long]$peOffset + 22
        $characteristics = $reader.ReadUInt16()
        if (($characteristics -band 0x0002) -eq 0 -or ($characteristics -band 0x2000) -ne 0 -or $reader.ReadUInt16() -ne 0x20b) {
            throw 'Expected PE32+ executable image, not a DLL'
        }
    } finally {
        $reader.Dispose()
    }
}

# NSH 0.11.1 windows.rs::output_paths + zip_dir document a single canonical
# app folder, named executable, app.json, bytecode, and same-name ZIP. A
# sibling installer is optional, never selected for launch.
function Assert-StudioPackage([string]$Output) {
    $appDir = Join-Path $Output $StudioName
    $exe = Join-Path $appDir "$StudioName.exe"
    $manifest = Join-Path $appDir 'nsh/app.json'
    $bundle = Join-Path $appDir 'nsh/bundle.nshc'
    $zip = Join-Path $Output "$StudioName.zip"
    foreach ($dir in @($Output, $appDir, (Join-Path $appDir 'nsh'))) {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) { throw "Missing package directory: $dir" }
        if ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Redirected package directory: $dir"
        }
    }
    foreach ($path in @($exe,$manifest,$bundle,$zip)) { $null = Get-RequiredFile $path }
    $apps = @(Get-ChildItem -LiteralPath $appDir -File -Recurse -Force -Filter '*.exe')
    if ($apps.Count -ne 1 -or $apps[0].FullName -cne ([IO.Path]::GetFullPath($exe))) {
        throw 'Missing or ambiguous executable inside canonical app directory'
    }
    foreach ($aux in @(Get-ChildItem -LiteralPath $Output -File -Force -Filter '*.exe')) {
        if ($aux.Name -cne "$StudioName-setup.exe") { throw "Unexpected auxiliary executable: $($aux.Name)" }
    }
    Assert-WindowsExe $exe
    $info = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($info.name -cne $StudioName -or $info.id -cne $StudioId) {
        throw 'Package manifest does not identify ReachinStockings Studio'
    }
    # The distributed archive must contain byte-identical canonical files.
    # This is not a binary signature or a claim that the app ran.
    $hashes = [ordered]@{}
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        foreach ($relative in @("$StudioName.exe",'nsh/app.json','nsh/bundle.nshc')) {
            $path = Join-Path $appDir $relative
            $entryName = "$StudioName/$relative"
            $entries = @($archive.Entries | Where-Object { $_.FullName -ceq $entryName })
            if ($entries.Count -ne 1 -or $entries[0].Length -ne (Get-Item -LiteralPath $path).Length) {
                throw "Missing, ambiguous or wrong-size archive entry: $entryName"
            }
            $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
            $entryStream = $entries[0].Open()
            try {
                $entryHash = (Get-FileHash -InputStream $entryStream -Algorithm SHA256).Hash.ToLowerInvariant()
            } finally {
                $entryStream.Dispose()
            }
            if ($entryHash -cne $hash) { throw "Archive bytes differ from app directory: $entryName" }
            $hashes[$relative] = $hash
        }
    } finally {
        $archive.Dispose()
    }
    return [ordered]@{
        executable = [IO.Path]::GetFullPath($exe)
        bundle = [IO.Path]::GetFullPath($bundle)
        manifest = [IO.Path]::GetFullPath($manifest)
        zip = [IO.Path]::GetFullPath($zip)
        executable_sha256 = $hashes["$StudioName.exe"]
        bundle_sha256 = $hashes['nsh/bundle.nshc']
        manifest_sha256 = $hashes['nsh/app.json']
        zip_sha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}

function Assert-Refuses([scriptblock]$Action, [string]$Name, [string]$Reason) {
    $failed = $false
    try { $null = & $Action } catch {
        if (-not $_.Exception.Message.Contains($Reason)) {
            throw "Package validator refused $Name for the wrong reason: $($_.Exception.Message)"
        }
        $failed = $true
    }
    if (-not $failed) { throw "Package validator unexpectedly accepted $Name" }
    Write-Host "Package validator refused: $Name"
}
function Test-PackageValidator {
    # Pure accounting fixture, never executed. Real package verification is
    # a separate mandatory path below.
    $root = Join-Path ([IO.Path]::GetTempPath()) ("reachin-package-test-" + [Guid]::NewGuid().ToString('N'))
    New-FreshDirectory $root
    try {
        Assert-Refuses { New-FreshDirectory $root } 'stale destination' 'Package destination already exists'
        $appDir = Join-Path $root $StudioName
        New-Item -ItemType Directory -Path (Join-Path $appDir 'nsh') -Force | Out-Null
        $exe = Join-Path $appDir "$StudioName.exe"
        $info = Join-Path $appDir 'nsh/app.json'
        $bundle = Join-Path $appDir 'nsh/bundle.nshc'
        $zip = Join-Path $root "$StudioName.zip"
        $fake = [byte[]]::new(256)
        $fake[0]=0x4d; $fake[1]=0x5a; $fake[0x3c]=64
        $fake[64]=0x50; $fake[65]=0x45; $fake[68]=0x64; $fake[69]=0x86
        $fake[86]=2; $fake[88]=0x0b; $fake[89]=2
        [IO.File]::WriteAllBytes((Join-Path $root "$StudioName-setup.exe"),$fake)
        Assert-Refuses { Assert-StudioPackage $root } 'installer without app' 'Required package file missing'
        [IO.File]::WriteAllBytes($exe,$fake)
        [IO.File]::WriteAllText($info,(@{name=$StudioName;id=$StudioId} | ConvertTo-Json -Compress))
        [IO.File]::WriteAllBytes($bundle,[byte[]]@(1,2,3))
        [IO.Compression.ZipFile]::CreateFromDirectory($appDir,$zip,[IO.Compression.CompressionLevel]::Optimal,$true)
        $valid = Assert-StudioPackage $root
        if ($valid.executable -cne [IO.Path]::GetFullPath($exe)) { throw 'Wrong canonical executable selected' }
        $extra = Join-Path $appDir 'other.exe'
        [IO.File]::WriteAllBytes($extra,$fake)
        Assert-Refuses { Assert-StudioPackage $root } 'ambiguous app executables' 'Missing or ambiguous executable'
        Remove-Item -LiteralPath $extra
        [IO.File]::WriteAllText($info,'{"name":"Other","id":"com.example.other"}')
        Assert-Refuses { Assert-StudioPackage $root } 'wrong app identity' 'Package manifest does not identify'
        [IO.File]::WriteAllText($info,(@{name=$StudioName;id=$StudioId} | ConvertTo-Json -Compress))
        [IO.File]::WriteAllBytes($bundle,[byte[]]@(4,5,6))
        Assert-Refuses { Assert-StudioPackage $root } 'mismatched archive bytes' 'Archive bytes differ'
        [IO.File]::WriteAllBytes($exe,[byte[]]@(1,2,3))
        Assert-Refuses { Assert-StudioPackage $root } 'not a Windows PE' 'Expected DOS executable header'
        Write-Host 'Package validator controls passed (synthetic files, never executed).'
    } finally {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}

if ($Mode -ceq 'SelfTest') {
    Test-PackageValidator
    return
}
if (-not $IsWindows) { throw 'Windows Studio packaging requires Windows and MSVC Build Tools.' }
$nsh = (Get-Command nsh -CommandType Application -ErrorAction Stop).Source
$version = (& $nsh --version).Trim()
if ($LASTEXITCODE -ne 0 -or $version -cnotmatch '^nsh 0\.11\.1(?:\s|$)') {
    throw "Expected pinned nsh 0.11.1, got '$version'"
}
Push-Location -LiteralPath $Repo
try {
    if ($Mode -in @('Dev','ReleaseDev')) {
        if ($Mode -ceq 'ReleaseDev') { & $nsh run --release apps/reachin-studio }
        else { & $nsh run apps/reachin-studio }
        exit $LASTEXITCODE
    }
    $config = Get-Content -Raw -LiteralPath 'apps/reachin-studio/nsh.json' | ConvertFrom-Json
    if ($config.name -cne $StudioName -or $config.id -cne $StudioId -or $config.rust -cne '.') {
        throw 'Unexpected Studio package identity or native module configuration'
    }
    # Preserve old packages and never recursively select/reuse their EXEs.
    $studioDir = Join-Path $Repo 'apps/reachin-studio'
    $nshDir = Join-Path $studioDir '.nsh'
    $baseDir = Join-Path $nshDir 'out'
    foreach ($dir in @($studioDir,$nshDir,$baseDir)) {
        if (-not (Test-Path -LiteralPath $dir)) {
            New-Item -ItemType Directory -Path $dir -ErrorAction Stop | Out-Null
        }
        $info = Get-Item -LiteralPath $dir -Force
        if (-not $info.PSIsContainer -or ($info.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing non-directory or redirected output root: $dir"
        }
    }
    if (-not $OutputName) { $OutputName = "package-$([Guid]::NewGuid().ToString('N'))" }
    $out = Join-Path $baseDir $OutputName
    New-FreshDirectory $out
    Write-Host "Packaging fresh Windows Studio to $out"
    & $nsh package apps/reachin-studio --target windows -o $out
    if ($LASTEXITCODE -ne 0) { throw "nsh package failed with exit $LASTEXITCODE" }
    $receipt = Assert-StudioPackage $out
    $receipt.schema = 1
    $receipt.nsh = $version
    $receipt.source_commit = (& git rev-parse HEAD).Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read source commit for package receipt' }
    $receipt.source_tree = (& git rev-parse 'HEAD^{tree}').Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read source tree for package receipt' }
    $dirty = @(& git status --porcelain --untracked-files=normal)
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read source state for package receipt' }
    $receipt.source_dirty = $dirty.Count -ne 0
    $receiptPath = Join-Path $out 'studio-package-receipt.json'
    $receipt | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $receiptPath -Encoding utf8
    Write-Host "Verified Studio package: $($receipt.executable)"
    Write-Host "Studio package receipt: $receiptPath"
    if ($Mode -ceq 'BuildOnly') { return }
    # Only the exact validated app binary is launched; no installer, stale
    # package, or first-match recursive search.
    $proc = Start-Process -FilePath $receipt.executable -WorkingDirectory $Repo -PassThru -Wait
    exit $proc.ExitCode
} finally {
    Pop-Location
}
