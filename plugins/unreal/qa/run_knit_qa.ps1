param(
    [Parameter(Mandatory)][string]$Engine,
    [Parameter(Mandatory)][string]$Plugin,
    [Parameter(Mandatory)][string]$Out,
    [string]$LocalCache = '',
    [string]$LegacyDLL = '',
    [switch]$DisableSubstrate,
    [ValidateRange(30,3600)][int]$TimeoutSeconds = 360
)
$ErrorActionPreference='Stop'
$Engine=(Resolve-Path -LiteralPath $Engine).Path
$Plugin=(Resolve-Path -LiteralPath $Plugin).Path
$Out=[IO.Path]::GetFullPath($Out)
if(Test-Path -LiteralPath $Out){throw "Refusing to reuse knit QA directory: $Out"}
$Editor=Join-Path $Engine 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
$CoreBinary='Binaries\ThirdParty\Reachin\Win64\reachin_ffi.dll'
foreach($Required in @($Editor,(Join-Path $Plugin 'ReachinStockings.uplugin'),
    (Join-Path $Plugin $CoreBinary),(Join-Path $Plugin 'Resources\black.rsk.json'),
    (Join-Path $Plugin 'Binaries\Win64\UnrealEditor-ReachinStockingsEditor.dll'))){
    if(!(Test-Path -LiteralPath $Required -PathType Leaf)){throw "Missing native QA prerequisite: $Required"}
}
if(!$DisableSubstrate){
    if(!$LegacyDLL){throw 'Substrate QA requires an ABI-compatible prior DLL without kind 7 for the actual old-library negative.'}
    $LegacyDLL=(Resolve-Path -LiteralPath $LegacyDLL).Path
    if((Get-FileHash -LiteralPath $LegacyDLL).Hash -eq (Get-FileHash -LiteralPath (Join-Path $Plugin $CoreBinary)).Hash){throw 'Old-library fixture is the current DLL.'}
}
if(!$LocalCache){$LocalCache=Join-Path $Out 'DerivedDataCache'}
$Substrate=if($DisableSubstrate){'False'}else{'True'}
function New-Project([string]$Project,[bool]$Old){
    $ProjectFile=Join-Path $Project 'ReachinQA.uproject'
    New-Item -ItemType Directory -Path (Join-Path $Project 'Config'),(Join-Path $Project 'Plugins'),(Join-Path $Project 'Content')|Out-Null
    $Staged=Join-Path $Project 'Plugins\ReachinStockings'
    Copy-Item -LiteralPath $Plugin -Destination $Staged -Recurse
    if($Old){Copy-Item -LiteralPath $LegacyDLL -Destination (Join-Path $Staged $CoreBinary) -Force}
    @{FileVersion=3;DisableEnginePluginsByDefault=$true;Plugins=@(@{Name='ReachinStockings';Enabled=$true})}|
        ConvertTo-Json -Depth 5|Set-Content -LiteralPath $ProjectFile -Encoding utf8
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
    return $ProjectFile
}
function Run-Case([string]$ProjectFile,[string]$Case,[bool]$Old){
    $Key=if($Old){'LegacyDLL-'+$Case}else{$Case}
    $Log=Join-Path $Out "$Key.log"
    $Report=Join-Path $Out "$Key-report"
    $Test="ReachinStockings.KnitDirection.$Case"
    $Args=@(('"{0}"' -f $ProjectFile),'-unattended','-d3d12','-sm6','-AllowCommandletRendering','-RenderOffscreen',
        '-NoSplash','-NoSound','-NoLiveCoding','-nop4','-ddc=ReachinQA',
        ('-LocalDataCachePath="{0}"' -f $LocalCache),
        ('-ExecCmds="Automation RunTests {0}"' -f $Test),
        '-TestExit="Automation Test Queue Empty"',
        ('-ABSLOG="{0}"' -f $Log),('-ReportExportPath="{0}"' -f $Report))
    if($Old){$Args+='-ReachinKnitExpectMissing'}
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
    if($Case -eq 'Payload'){
        $ExpectedAxis=if($DisableSubstrate -or $Old){'0'}else{'1'}
        $ExpectedMode=if($DisableSubstrate){'0'}else{'1'}
        if(!($Lines|Select-String "REACHIN_UE98B_PAYLOAD_PASS substrate=$ExpectedMode axis=$ExpectedAxis" -Quiet)){throw 'Wrong native knit payload mode'}
    }
    if($Case -eq 'WorldCoupon'){
        if(@($Lines|Select-String 'LogAutomationController: REACHIN_UE98B_SAMPLE ').Count -ne 8 -or
           @($Lines|Select-String 'LogAutomationController: REACHIN_UE98B_WORLD ').Count -ne 9){throw 'Missing native texture or actual world-mesh readbacks'}
    }
    Write-Host $Adapter[0].Line
    $Lines|Select-String 'REACHIN_UE98B_|Test Completed'
}
$ProjectFile=New-Project (Join-Path $Out 'Project') $false
foreach($Case in @('Payload','WorldCoupon','Generate','Reopen')){Run-Case $ProjectFile $Case $false}
if(!$DisableSubstrate){
    $OldProject=New-Project (Join-Path $Out 'LegacyDLL-Project') $true
    Run-Case $OldProject 'Payload' $true
}
Write-Host 'Native knit payload, periodic tile and actual signed world mesh coupon, generation and fresh-editor reopen passed.'
