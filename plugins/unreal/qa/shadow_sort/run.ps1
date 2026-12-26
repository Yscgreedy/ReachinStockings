#requires -Version 7.0
param(
    [Parameter(Mandatory)][string]$Engine,
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Fixtures,
    [switch]$BaseOnly
)
$ErrorActionPreference = 'Stop'
$Engine = (Resolve-Path -LiteralPath $Engine).Path
$Project = (Resolve-Path -LiteralPath $Project).Path
$Fixtures = (Resolve-Path -LiteralPath $Fixtures).Path
$Exe = Join-Path $Engine 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
$ProjectDir = Split-Path -Parent $Project
if ((Split-Path -Leaf $Project) -ne 'ReachinQA.uproject' -or
    -not (Test-Path -LiteralPath (Join-Path $ProjectDir 'Content\RSLookdev\final\charcoal\Lookdev.umap')) -or
    -not (Test-Path -LiteralPath (Join-Path $ProjectDir 'Content\RSLookdev\final\mist\Lookdev.umap'))) {
    throw 'Use an isolated ReachinQA.uproject copy containing both saved synthetic lookdev maps.'
}
if ((Test-Path -LiteralPath $Output) -or -not (Test-Path -LiteralPath $Exe)) {
    throw 'Provide a fresh output path and the Unreal engine location.'
}
# Record the exact frozen inputs actually present in this disposable project. Do
# not use directory timestamps, build names, or the recipe alone as identity.
$Plugin = Join-Path $ProjectDir 'Plugins\ReachinStockings'
$Worker = Join-Path $Plugin 'Source\ReachinStockingsEditor\Private\ReachinShadowSortQA.cpp'
$FrozenContent = Join-Path $ProjectDir 'Content\RSLookdev\final'
foreach ($Name in @('charcoal.json','mist.json','charcoal_baseline.rsk.json','mist_baseline.rsk.json',
                    'charcoal_mat.rsk.json','mist_mat.rsk.json')) {
    if (-not (Test-Path -LiteralPath (Join-Path $Fixtures $Name) -PathType Leaf)) {
        throw "Missing frozen synthetic fixture: $Name"
    }
}
if ((Get-FileHash -LiteralPath $Worker).Hash -ne
    (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'ReachinShadowSortQA.cpp')).Hash) {
    throw 'Staged worker does not match the QA source beside this script.'
}
function Get-InputManifest {
    $Entries = [System.Collections.Generic.List[object]]::new()
    function Add-Input([string]$Kind, [string]$Root, [string]$File) {
        $Relative = [System.IO.Path]::GetRelativePath($Root, $File).Replace('\','/')
        $Entries.Add([ordered]@{kind=$Kind; path=$Relative; sha256=(Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()})
    }
    Add-Input 'build' $Engine $Exe
    Add-Input 'build' $ProjectDir $Project
    Add-Input 'build' $Plugin $Worker
    $DLLs = @(Get-ChildItem -LiteralPath $Plugin -Recurse -File -Filter '*.dll' | Sort-Object FullName)
    if (-not ($DLLs.Name -contains 'UnrealEditor-ReachinStockingsEditor.dll') -or
        -not ($DLLs.Name -contains 'reachin_ffi.dll')) {
        throw 'Missing compiled QA plugin or native-core DLL'
    }
    foreach ($F in $DLLs) { Add-Input 'build' $Plugin $F.FullName }
    foreach ($F in @(Get-ChildItem -LiteralPath (Join-Path $ProjectDir 'Config') -File -Filter '*.ini' | Sort-Object FullName)) {
        Add-Input 'config' $ProjectDir $F.FullName
    }
    foreach ($F in @(Get-ChildItem -LiteralPath $Fixtures -File -Filter '*.json' | Sort-Object FullName)) {
        Add-Input 'fixture' $Fixtures $F.FullName
    }
    foreach ($F in @(Get-ChildItem -LiteralPath $FrozenContent -Recurse -File |
                     Where-Object { $_.Extension -in @('.umap','.uasset','.uexp','.ubulk') } | Sort-Object FullName)) {
        $Kind = if ($F.Extension -eq '.umap') { 'map' } else { 'material_and_mesh_asset' }
        Add-Input $Kind $ProjectDir $F.FullName
    }
    foreach ($File in @('Engine\Content\BasicShapes\Plane.uasset','Engine\Content\EngineMaterials\DefaultMaterial.uasset',
                     'Engine\Content\EngineMaterials\WorldGridMaterial.uasset')) {
        Add-Input 'engine_coupon_asset' $Engine (Join-Path $Engine $File)
    }
    return ([ordered]@{schema='reachin-shadow-inputs-v1'; entries=@($Entries)} | ConvertTo-Json -Depth 10 -Compress)
}
$Output = (New-Item -ItemType Directory -Path $Output).FullName
$Manifest = Get-InputManifest
$ManifestPath = Join-Path $Output 'run-inputs.json'
[System.IO.File]::WriteAllText($ManifestPath, $Manifest, [System.Text.UTF8Encoding]::new($false))
$Identity = (Get-FileHash -LiteralPath $ManifestPath -Algorithm SHA256).Hash.ToLowerInvariant()
$Profiles = @(@{Name='base'; VSM=1; AA=2})
if (-not $BaseOnly) { $Profiles += @(@{Name='novsm'; VSM=0; AA=2}, @{Name='noaa'; VSM=1; AA=0}) }
foreach ($P in $Profiles) {
    $Tag = $P.Name
    $Log = Join-Path $Output "$Tag-editor.log"
    $Report = Join-Path $Output "$Tag-automation"
    $Args = @(
        ('"{0}"' -f $Project), '-unattended', '-d3d12', '-sm6', '-AllowCommandletRendering',
        '-RenderOffscreen', '-NoSplash', '-NoSound', '-NoLiveCoding', '-nop4',
        ('-ReachinShadowOutput="{0}"' -f $Output), "-ReachinShadowProfile=$Tag", "-ReachinInputIdentity=$Identity",
        ('-ini:Engine:[/Script/Engine.RendererSettings]:r.Shadow.Virtual.Enable={0}' -f $P.VSM),
        ('-ini:Engine:[/Script/Engine.RendererSettings]:r.AntiAliasingMethod={0}' -f $P.AA),
        '-ExecCmds="Automation RunTests ReachinStockings.Lookdev.ShadowSort101"',
        '-TestExit="Automation Test Queue Empty"', ('-ABSLOG="{0}"' -f $Log),
        ('-ReportExportPath="{0}"' -f $Report)
    )
    $Proc = Start-Process -FilePath $Exe -ArgumentList $Args -WindowStyle Hidden -PassThru
    if (-not $Proc.WaitForExit(480000)) {
        if (-not $Proc.HasExited) { $Proc.Kill() }
        throw "Scoped QA editor timed out: $Log"
    }
    if ($Proc.ExitCode -ne 0) { throw "QA editor exited $($Proc.ExitCode): $Log" }
    $Index = Get-Content -LiteralPath (Join-Path $Report 'index.json') -Raw | ConvertFrom-Json
    $Target = @($Index.tests | Where-Object { $_.fullTestPath -eq 'ReachinStockings.Lookdev.ShadowSort101' })
    if ($Target.Count -ne 1 -or $Target[0].errors -ne 0 -or $Target[0].state -ne 'Success' -or
        -not (Test-Path -LiteralPath (Join-Path $Output "$Tag.json"))) {
        throw "Missing successful target result for $Tag. See $Log and $Report"
    }
    if ((Get-InputManifest) -cne $Manifest) { throw "Frozen inputs changed during $Tag; abandon the result" }
}
