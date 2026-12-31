@echo off
setlocal DisableDelayedExpansion
if /i "%~1"=="--help" if "%~2"=="" goto help
if /i "%~1"=="--build-only" if "%~2"=="" goto build
if /i "%~1"=="--dev" if "%~2"=="" goto dev
if /i "%~1"=="--release-dev" if "%~2"=="" goto release_dev
if not "%~1"=="" goto usage_error
set "MODE=Launch"
goto run

:build
set "MODE=BuildOnly"
goto run
:dev
set "MODE=Dev"
goto run
:release_dev
set "MODE=ReleaseDev"
goto run

:run
where pwsh >nul 2>&1
if errorlevel 1 (
    echo PowerShell 7 was not found on PATH. Install PowerShell 7 and nsh 0.11.1. 1>&2
    exit /b 1
)
pwsh -NoLogo -NoProfile -File "%~dp0ci\windows\studio-package.ps1" -Mode "%MODE%"
exit /b %errorlevel%

:usage_error
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --release-dev ^| --help] 1>&2
exit /b 2

:help
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --release-dev ^| --help]
echo Packages and launches the Option A Native TSX ReachinStockings Studio ^(PowerShell 7, nsh 0.11.1^).
echo   ^(no args^)      Create a fresh Windows package, verify its exact executable, manifest, bytecode and ZIP, then launch.
echo   --build-only   Create and verify a fresh package under apps\reachin-studio\.nsh\out without launching.
echo   --dev          Launch the TSX hot-reload dev shell via nsh run apps\reachin-studio.
echo   --release-dev  Launch a fast local release shell via nsh run --release apps\reachin-studio ^(without LTO packaging^).
echo   --help         Show this usage message.
exit /b 0
