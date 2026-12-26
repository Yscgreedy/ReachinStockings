param(
    [Parameter(Mandatory)][string]$Engine,
    [Parameter(Mandatory)][string]$Plugin,
    [Parameter(Mandatory)][string]$Out
)

$ErrorActionPreference = 'Stop'
$Engine = (Resolve-Path -LiteralPath $Engine).Path
$Plugin = (Resolve-Path -LiteralPath $Plugin).Path
$Out = [IO.Path]::GetFullPath($Out)
if (Test-Path -LiteralPath $Out) { throw "Refusing to reuse QA directory: $Out" }

$Editor = Join-Path $Engine 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
$CoreRel = 'Binaries\ThirdParty\Reachin\Win64\reachin_ffi.dll'
foreach ($Required in @($Editor, (Join-Path $Plugin 'ReachinStockings.uplugin'),
    (Join-Path $Plugin $CoreRel), (Join-Path $Plugin 'Resources\qa\asset-v1-expected.json'),
    (Join-Path $Plugin 'Resources\qa\cc0_female_lower.obj'))) {
    if (!(Test-Path -LiteralPath $Required -PathType Leaf)) { throw "Missing QA prerequisite: $Required" }
}
New-Item -ItemType Directory -Path $Out | Out-Null

function New-QAProject([string]$Name, [bool]$IncludeCore) {
    $ProjectDir = Join-Path $Out $Name
    $TargetPlugin = Join-Path $ProjectDir 'Plugins\ReachinStockings'
    New-Item -ItemType Directory -Path $TargetPlugin | Out-Null
    $ProjectFile = Join-Path $ProjectDir 'ReachinQA.uproject'
    @{
        FileVersion = 3
        DisableEnginePluginsByDefault = $true
        Plugins = @(@{ Name = 'ReachinStockings'; Enabled = $true })
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $ProjectFile -Encoding utf8
    $Config = Join-Path $ProjectDir 'Config'
    New-Item -ItemType Directory -Path $Config | Out-Null
    @'
[/Script/EngineSettings.GameMapsSettings]
EditorStartupMap=/Engine/Maps/Entry.Entry
GameDefaultMap=/Engine/Maps/Entry.Entry

[DerivedDataCacheGraphs]
ReachinQA=(Local)
'@ | Set-Content -LiteralPath (Join-Path $Config 'DefaultEngine.ini') -Encoding utf8
    foreach ($Entry in Get-ChildItem -LiteralPath $Plugin -Recurse -File) {
        $Relative = $Entry.FullName.Substring($Plugin.Length).TrimStart('\', '/')
        if (!$IncludeCore -and $Relative -eq $CoreRel) { continue }
        $Destination = Join-Path $TargetPlugin $Relative
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Destination)) | Out-Null
        Copy-Item -LiteralPath $Entry.FullName -Destination $Destination
    }
    return $ProjectFile
}

function Run-QATest([string]$Project, [string]$Test, [string]$Marker, [string]$Name, [string]$Extra = '') {
    $Log = Join-Path $Out "$Name.log"
    $Report = Join-Path $Out "$Name-report"
    $Args = @('"{0}"' -f $Project) + @(
        '-unattended', '-NullRHI', '-NoSplash', '-NoSound', '-nop4', '-NoLiveCoding',
        '-ddc=ReachinQA', ('-LocalDataCachePath="{0}"' -f (Join-Path $Out 'DerivedDataCache')), ('-ExecCmds="Automation RunTests ReachinStockings.UE68.{0}"' -f $Test),
        '-TestExit="Automation Test Queue Empty"', ('-ABSLOG="{0}"' -f $Log),
        ('-ReportExportPath="{0}"' -f $Report)
    )
    if ($Extra) { $Args += $Extra }
    $Job = Start-Process -FilePath $Editor -ArgumentList $Args -WindowStyle Hidden -PassThru
    if (!$Job.WaitForExit(300000)) {
        $Job.Kill()
        throw "ReachinStockings $Name test timed out: $Log"
    }
    if (($Job.ExitCode -ne 0) -or
        !(Select-String -LiteralPath $Log -Pattern $Marker -SimpleMatch -Quiet) -or
        !(Select-String -LiteralPath $Log -Pattern ('Result=\{Success\}.*ReachinStockings\.UE68\.' + $Test) -Quiet)) {
        throw "ReachinStockings $Name test failed or never completed: $Log"
    }
    Write-Host "$Name passed: $Log"
}

$Valid = New-QAProject 'Valid' $true
Run-QATest $Valid 'Generate' 'REACHIN_UE68_GENERATE_PASS' 'generate'
Run-QATest $Valid 'Reopen' 'REACHIN_UE68_REOPEN_PASS' 'reopen'

$Missing = New-QAProject 'Missing' $false
Run-QATest $Missing 'CoreError' 'REACHIN_UE68_CORE_ERROR_PASS' 'missing' '-ReachinExpectMissingCore'

$Wrong = New-QAProject 'Wrong' $false
$WrongCore = Join-Path (Split-Path -Parent $Wrong) "Plugins\ReachinStockings\$CoreRel"
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($WrongCore)) | Out-Null
& rustc --edition 2024 --crate-type cdylib --target x86_64-pc-windows-msvc (Join-Path $PSScriptRoot 'incompatible_core.rs') -o $WrongCore
if ($LASTEXITCODE) { throw "Could not build incompatible ABI test DLL: $LASTEXITCODE" }
Run-QATest $Wrong 'CoreError' 'REACHIN_UE68_CORE_ERROR_PASS' 'incompatible' '-ReachinExpectIncompatibleCore'
