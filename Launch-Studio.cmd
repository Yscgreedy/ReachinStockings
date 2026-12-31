@echo off
setlocal DisableDelayedExpansion
if /i "%~1"=="--help" if "%~2"=="" goto help
if /i "%~1"=="--build-only" if "%~2"=="" goto package
if /i "%~1"=="--dev" if "%~2"=="" goto dev
if /i "%~1"=="--release-dev" if "%~2"=="" goto release_dev
if not "%~1"=="" goto usage_error

:package
where nsh >nul 2>&1
if errorlevel 1 goto missing_nsh
pushd "%~dp0" || exit /b 1
nsh package apps\reachin-studio --target windows -o apps\reachin-studio\.nsh\out
set "status=%errorlevel%"
if not "%status%"=="0" (
    popd
    exit /b %status%
)
if /i "%~1"=="--build-only" (
    popd
    exit /b 0
)
set "STUDIO_EXE="
for /r "apps\reachin-studio\.nsh\out" %%F in (*.exe) do (
    if not defined STUDIO_EXE set "STUDIO_EXE=%%~fF"
)
if not defined STUDIO_EXE (
    echo Packaged Studio executable was not found under apps\reachin-studio\.nsh\out. 1>&2
    popd
    exit /b 1
)
"%STUDIO_EXE%"
set "status=%errorlevel%"
popd
exit /b %status%

:dev
where nsh >nul 2>&1
if errorlevel 1 goto missing_nsh
pushd "%~dp0" || exit /b 1
nsh run apps\reachin-studio
set "status=%errorlevel%"
popd
exit /b %status%

:release_dev
where nsh >nul 2>&1
if errorlevel 1 goto missing_nsh
pushd "%~dp0" || exit /b 1
nsh run --release apps\reachin-studio
set "status=%errorlevel%"
popd
exit /b %status%

:usage_error
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --release-dev ^| --help] 1>&2
exit /b 2

:missing_nsh
echo nsh CLI (0.11.1) was not found on PATH. Install nsh 0.11.1 and see README.md. 1>&2
exit /b 1

:help
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --release-dev ^| --help]
echo Packages and launches the Option A Native TSX ReachinStockings Studio (requires nsh 0.11.1).
echo   (no args)      Package via nsh package apps\reachin-studio --target windows -o apps\reachin-studio\.nsh\out and launch the packaged executable.
echo   --build-only   Package the Windows Studio app without launching.
echo   --dev          Launch the TSX hot-reload dev shell via nsh run apps\reachin-studio.
echo   --release-dev  Launch a fast local release shell via nsh run --release apps\reachin-studio (without LTO packaging).
echo   --help         Show this usage message.
exit /b 0
