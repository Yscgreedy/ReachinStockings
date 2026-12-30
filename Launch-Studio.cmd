@echo off
setlocal DisableDelayedExpansion
if /i "%~1"=="--help" if "%~2"=="" goto help
if /i "%~1"=="--build-only" if "%~2"=="" goto cargo
if /i "%~1"=="--dev" if "%~2"=="" goto dev
if not "%~1"=="" goto usage_error

:cargo
where cargo.exe >nul 2>&1
if errorlevel 1 goto missing_cargo
pushd "%~dp0" || exit /b 1
if /i "%~1"=="--build-only" (
    cargo.exe build --locked --release --manifest-path apps\reachin-studio\Cargo.toml
) else (
    cargo.exe run --locked --release --manifest-path apps\reachin-studio\Cargo.toml
)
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

:usage_error
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --help] 1>&2
exit /b 2

:missing_cargo
echo Cargo was not found on PATH. Install stable Rust for Windows MSVC and see README.md. 1>&2
exit /b 1

:missing_nsh
echo nsh CLI (0.11.1) was not found on PATH. Install nsh 0.11.1 to run the Hybrid TSX dev shell (--dev), or run Launch-Studio.cmd without --dev for the Release Rust binary. 1>&2
exit /b 1

:help
echo Usage: Launch-Studio.cmd [--build-only ^| --dev ^| --help]
echo Builds and launches the locked Release version of ReachinStockings Studio.
echo   --build-only  Build the locked Release Rust binary without launching.
echo   --dev         Launch the Option A Hybrid TSX hot-reload dev shell via nsh run apps\reachin-studio.
echo   --help        Show this usage message.
exit /b 0
