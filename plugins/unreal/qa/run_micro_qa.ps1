param(
    [Parameter(Mandatory)][string]$Engine,
    [Parameter(Mandatory)][string]$Plugin,
    [Parameter(Mandatory)][string]$Out,
    [string]$LocalCache = '',
    [switch]$DisableSubstrate,
    [ValidateRange(30,3600)][int]$TimeoutSeconds = 360
)
$ErrorActionPreference='Stop'
$Engine=(Resolve-Path -LiteralPath $Engine).Path
$Plugin=(Resolve-Path -LiteralPath $Plugin).Path
$Out=[IO.Path]::GetFullPath($Out)
if(Test-Path -LiteralPath $Out){throw "Refusing to reuse micro QA directory: $Out"}
$Editor=Join-Path $Engine 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
foreach($Required in @($Editor,(Join-Path $Plugin 'ReachinStockings.uplugin'),
    (Join-Path $Plugin 'Binaries\ThirdParty\Reachin\Win64\reachin_ffi.dll'),
    (Join-Path $Plugin 'Binaries\Win64\UnrealEditor-ReachinStockingsEditor.dll'))){
    if(!(Test-Path -LiteralPath $Required -PathType Leaf)){throw "Missing native QA prerequisite: $Required"}
}
if(!$LocalCache){$LocalCache=Join-Path $Out 'DerivedDataCache'}
$Project=Join-Path $Out 'Project'
$ProjectFile=Join-Path $Project 'ReachinQA.uproject'
New-Item -ItemType Directory -Path (Join-Path $Project 'Config'),(Join-Path $Project 'Plugins'),(Join-Path $Project 'Content')|Out-Null
Copy-Item -LiteralPath $Plugin -Destination (Join-Path $Project 'Plugins\ReachinStockings') -Recurse
@{FileVersion=3;DisableEnginePluginsByDefault=$true;Plugins=@(@{Name='ReachinStockings';Enabled=$true})}|
    ConvertTo-Json -Depth 5|Set-Content -LiteralPath $ProjectFile -Encoding utf8
$Substrate=if($DisableSubstrate){'False'}else{'True'}
@"
[/Script/EngineSettings.GameMapsSettings]
EditorStartupMap=/Engine/Maps/Entry.Entry
GameDefaultMap=/Engine/Maps/Entry.Entry

[/Script/Engine.RendererSettings]
r.Substrate=$Substrate

[/Script/WindowsTargetPlatform.WindowsTargetSettings]
DefaultGraphicsRHI=DefaultGraphicsRHI_DX12
!D3D12TargetedShaderFormats=ClearArray
+D3D12TargetedShaderFormats=PCD3D_SM6

[DerivedDataCacheGraphs]
ReachinQA=(EnginePak=InstalledEnginePak,Local)
"@|Set-Content -LiteralPath (Join-Path $Project 'Config\DefaultEngine.ini') -Encoding utf8

foreach($Case in @('Payload','NativeCoupon','Generate','Reopen')){
    $Log=Join-Path $Out "$Case.log"
    $Report=Join-Path $Out "$Case-report"
    $Test="ReachinStockings.MicroNormals.$Case"
    $Args=@(('"{0}"' -f $ProjectFile),'-unattended','-d3d12','-sm6','-AllowCommandletRendering','-RenderOffscreen',
        '-NoSplash','-NoSound','-NoLiveCoding','-nop4','-ddc=ReachinQA',
        ('-LocalDataCachePath="{0}"' -f $LocalCache),
        ('-ExecCmds="Automation RunTests {0}"' -f $Test),
        '-TestExit="Automation Test Queue Empty"',
        ('-ABSLOG="{0}"' -f $Log),('-ReportExportPath="{0}"' -f $Report))
    $Run=Start-Process -FilePath $Editor -ArgumentList $Args -WindowStyle Hidden -PassThru
    if(!$Run.WaitForExit($TimeoutSeconds*1000)){
        if(!$Run.HasExited){$Run.Kill()}
        throw "Scoped editor PID $($Run.Id) timed out: $Log"
    }
    if($Run.ExitCode -ne 0){throw "$Test failed ($($Run.ExitCode)): $Log"}
    $Result=Get-Content -LiteralPath (Join-Path $Report 'index.json') -Raw|ConvertFrom-Json
    if($Result.tests.Count -ne 1 -or $Result.tests[0].fullTestPath -ne $Test -or
        $Result.tests[0].state -ne 'Success' -or $Result.tests[0].errors -ne 0 -or
        $Result.failed -ne 0 -or $Result.notRun -ne 0){throw "Missing passing report for $Test"}
    $Lines=Get-Content -LiteralPath $Log
    $Chosen=@($Lines|Select-String 'Chosen D3D12 Adapter Id = (\d+)'|Select-Object -Last 1)
    if($Chosen.Count -ne 1){throw 'No selected D3D12 adapter'}
    $AdapterId=$Chosen[0].Matches[0].Groups[1].Value
    $Adapter=@($Lines|Select-String ('Found D3D12 adapter '+$AdapterId+': ')|Select-Object -First 1)
    if($Adapter.Count -ne 1 -or $Adapter[0].Line -match 'Microsoft Basic Render Driver|WARP|Software Adapter' -or
        !($Lines|Select-String 'RHI D3D12 with Feature Level SM6 is supported and will be used' -Quiet)){
        throw 'Expected physical D3D12 SM6 adapter'}
    if($Case -eq 'NativeCoupon'){
        $Samples=@($Lines|Select-String 'LogAutomationController: REACHIN_UE98_SAMPLE ')
        if($Samples.Count -ne 8){throw "Expected eight actual native texture samples"}
        $ExpectedMode=if($DisableSubstrate){'Non-Substrate Default Lit'}else{'Substrate thin Slab'}
        if(!($Lines|Select-String ('REACHIN_UE98_NATIVE_COUPON_PASS '+$ExpectedMode) -Quiet)){
            throw "Native coupon mode was not $ExpectedMode"
        }
    }
    Write-Host $Adapter[0].Line
    $Lines|Select-String 'REACHIN_UE98_|Test Completed'
}
Write-Host 'Native micro payload, physical coupon, independent generation and fresh-editor reopen passed.'
