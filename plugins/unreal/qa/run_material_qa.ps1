param(
    [Parameter(Mandatory)][string]$Engine,
    [Parameter(Mandatory)][string]$Plugin,
    [Parameter(Mandatory)][string]$Out,
    [string]$LocalCache = '',
    [ValidateRange(30,3600)][int]$TimeoutSeconds = 360
)

$ErrorActionPreference = 'Stop'
$Engine = (Resolve-Path -LiteralPath $Engine).Path
$Plugin = (Resolve-Path -LiteralPath $Plugin).Path
$Out = [IO.Path]::GetFullPath($Out)
if (Test-Path -LiteralPath $Out) { throw "Refusing to reuse QA directory: $Out" }
$Editor = Join-Path $Engine 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
foreach ($Required in @($Editor, (Join-Path $Plugin 'ReachinStockings.uplugin'),
    (Join-Path $Plugin 'Binaries\ThirdParty\Reachin\Win64\reachin_ffi.dll'),
    (Join-Path $Plugin 'Resources\qa\cc0_female_lower.obj'),
    (Join-Path $Plugin 'Resources\black.rsk.json'))) {
    if (!(Test-Path -LiteralPath $Required -PathType Leaf)) { throw "Missing QA prerequisite: $Required" }
}
if ($LocalCache) {
    $LocalCache = (Resolve-Path -LiteralPath $LocalCache).Path
    if (!(Test-Path -LiteralPath $LocalCache -PathType Container)) { throw 'LocalCache must be a dedicated QA cache directory' }
} else {
    $LocalCache = Join-Path $Out 'DerivedDataCache'
}

$ProjectDir = Join-Path $Out 'Project'
$ProjectFile = Join-Path $ProjectDir 'ReachinQA.uproject'
$Config = Join-Path $ProjectDir 'Config'
$PluginDir = Join-Path $ProjectDir 'Plugins'
New-Item -ItemType Directory -Path $Config,$PluginDir,(Join-Path $ProjectDir 'Content') | Out-Null
Copy-Item -LiteralPath $Plugin -Destination (Join-Path $PluginDir 'ReachinStockings') -Recurse
@{
    FileVersion = 3
    DisableEnginePluginsByDefault = $true
    Plugins = @(@{ Name = 'ReachinStockings'; Enabled = $true })
} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $ProjectFile -Encoding utf8
@"
[/Script/EngineSettings.GameMapsSettings]
EditorStartupMap=/Engine/Maps/Entry.Entry
GameDefaultMap=/Engine/Maps/Entry.Entry

[/Script/Engine.RendererSettings]
r.Substrate=True

[/Script/WindowsTargetPlatform.WindowsTargetSettings]
DefaultGraphicsRHI=DefaultGraphicsRHI_DX12
!D3D12TargetedShaderFormats=ClearArray
+D3D12TargetedShaderFormats=PCD3D_SM6

[DerivedDataCacheGraphs]
ReachinQA=(EnginePak=InstalledEnginePak,Local)
"@ | Set-Content -LiteralPath (Join-Path $Config 'DefaultEngine.ini') -Encoding utf8

$Log = Join-Path $Out 'material.log'
$Report = Join-Path $Out 'material-report'
$Args = @('"{0}"' -f $ProjectFile) + @(
    '-unattended','-d3d12','-sm6','-AllowCommandletRendering','-RenderOffscreen',
    '-NoSplash','-NoSound','-NoLiveCoding','-nop4','-ddc=ReachinQA',
    ('-LocalDataCachePath="{0}"' -f $LocalCache),
    '-ExecCmds="Automation RunTests ReachinStockings.Material."',
    '-TestExit="Automation Test Queue Empty"', ('-ABSLOG="{0}"' -f $Log),
    ('-ReportExportPath="{0}"' -f $Report)
)
$Job = Start-Process -FilePath $Editor -ArgumentList $Args -WindowStyle Hidden -PassThru
if (!$Job.WaitForExit($TimeoutSeconds * 1000)) {
    $Job.Kill()
    # Only compiler children belonging to the timed-out editor.
    Get-CimInstance Win32_Process -Filter "name='ShaderCompileWorker.exe'" |
        Where-Object { $_.ParentProcessId -eq $Job.Id -and $_.CommandLine -match (' ' + $Job.Id + ' ') } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    throw "Native material QA timed out: $Log"
}
if ($Job.ExitCode -ne 0) { throw "Native material QA failed ($($Job.ExitCode)): $Log" }
$Result = Get-Content -LiteralPath (Join-Path $Report 'index.json') -Raw | ConvertFrom-Json
$Expected = @('ReachinStockings.Material.NativeGraphWithRenderer','ReachinStockings.Material.PayloadAndOptics')
$Passed = @($Result.tests | Where-Object { $_.state -eq 'Success' -and $_.errors -eq 0 } | ForEach-Object fullTestPath)
if ($Result.succeeded -ne 2 -or $Result.failed -ne 0 -or $Result.notRun -ne 0 -or
    $Result.inProcess -ne 0 -or $Result.succeededWithWarnings -ne 0 -or
    $Result.tests.Count -ne 2 -or @(Compare-Object $Expected $Passed).Count -ne 0) {
    throw "Native material automation report did not pass both tests: $Log"
}
$Lines = Get-Content -LiteralPath $Log
$Chosen = @($Lines | Select-String 'Chosen D3D12 Adapter Id = (\d+)' | Select-Object -Last 1)
if ($Chosen.Count -ne 1) { throw 'D3D12 selected adapter not reported' }
$AdapterID = $Chosen[0].Matches[0].Groups[1].Value
$Adapter = @($Lines | Select-String ('Found D3D12 adapter ' + $AdapterID + ': ') | Select-Object -First 1)
if ($Adapter.Count -ne 1 -or $Adapter[0].Line -match 'Microsoft Basic Render Driver|WARP|Software Adapter' -or
    !($Lines | Select-String 'RHI D3D12 with Feature Level SM6 is supported and will be used' -Quiet)) {
    throw 'Actual non-software DX12 SM6 adapter required'
}
$Markers = @('0deg','60deg','75deg','invalid-partition-linear-A-fallback','low-gloss-linear-ORM-G','high-gloss-linear-ORM-G')
foreach ($Probe in @('hole','opaque','20d','20d-stretched','100d','100d-stretched')) {
    $Markers += @("skin-$Probe-0", "skin-$Probe-60")
}
foreach ($Probe in @('hole','opaque','20d','20d-stretched','100d','100d-stretched','full','invalid','coupon')) {
    foreach ($Degrees in @(0,45,60,75,85)) {
        $Markers += "grazing-$Probe-$Degrees"
    }
}
foreach ($Label in $Markers) {
    if (@($Lines | Select-String ('REACHIN_UE69_LINEAR ' + [regex]::Escape($Label) + ' ')).Count -ne 1) {
        throw "Missing or repeated native linear coupon marker: $Label"
    }
}
if (!($Lines | Select-String 'REACHIN_UE69_STAGE Substrate thin Slab\+Weight' -Quiet)) {
    throw 'Expected native Substrate material stage'
}
Write-Host $Adapter[0].Line
$Lines | Select-String 'REACHIN_UE69_STAGE|REACHIN_UE69_LINEAR|Test Completed'
Write-Host "Native material QA passed both tests and $($Markers.Count) physical GPU readbacks: $Log"


# Run generation and reopen in different real-RHI editor processes, against
# the same disposable project. Do not infer persistence from an in-memory object.
foreach ($Case in @('Generate','Reopen')) {
    $CaseLog = Join-Path $Out ("assets-" + $Case + ".log")
    $CaseReport = Join-Path $Out ("assets-" + $Case + "-report")
    $TestName = "ReachinStockings.MaterialAssets.$Case"
    $CaseArgs = @('"{0}"' -f $ProjectFile) + @(
        '-unattended','-d3d12','-sm6','-AllowCommandletRendering','-RenderOffscreen',
        '-NoSplash','-NoSound','-NoLiveCoding','-nop4','-ddc=ReachinQA',
        ('-LocalDataCachePath="{0}"' -f $LocalCache),
        ('-ExecCmds="Automation RunTests {0}"' -f $TestName),
        '-TestExit="Automation Test Queue Empty"', ('-ABSLOG="{0}"' -f $CaseLog),
        ('-ReportExportPath="{0}"' -f $CaseReport)
    )
    $CaseJob = Start-Process -FilePath $Editor -ArgumentList $CaseArgs -WindowStyle Hidden -PassThru
    if (!$CaseJob.WaitForExit($TimeoutSeconds * 1000)) {
        $CaseJob.Kill()
        Get-CimInstance Win32_Process -Filter "name='ShaderCompileWorker.exe'" |
            Where-Object { $_.ParentProcessId -eq $CaseJob.Id -and $_.CommandLine -match (' ' + $CaseJob.Id + ' ') } |
            ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        throw "Native asset QA timed out: $CaseLog"
    }
    if ($CaseJob.ExitCode -ne 0) { throw "Native asset QA failed ($($CaseJob.ExitCode)): $CaseLog" }
    $CaseResult = Get-Content -LiteralPath (Join-Path $CaseReport 'index.json') -Raw | ConvertFrom-Json
    if ($CaseResult.succeeded -ne 1 -or $CaseResult.failed -ne 0 -or $CaseResult.notRun -ne 0 -or
        $CaseResult.inProcess -ne 0 -or $CaseResult.succeededWithWarnings -ne 0 -or
        $CaseResult.tests.Count -ne 1 -or $CaseResult.tests[0].fullTestPath -ne $TestName -or
        $CaseResult.tests[0].state -ne 'Success' -or $CaseResult.tests[0].errors -ne 0) {
        throw "Native asset automation did not pass $TestName; see $CaseLog"
    }
    $Marker = 'REACHIN_UE69_ASSETS_' + $Case.ToUpperInvariant() + '_PASS'
    $CaseLines = Get-Content -LiteralPath $CaseLog
    if (@($CaseLines | Select-String $Marker).Count -ne 1) {
        throw "Missing or repeated $Marker"
    }
    $CaseLines | Select-String $Marker
}
Write-Host "Native asset lifecycle and fresh-process readback passed."
