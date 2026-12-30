@echo off
setlocal DisableDelayedExpansion
if /i "%~1"=="--help" if "%~2"=="" goto help
if /i "%~1"=="--build-only" if "%~2"=="" goto cargo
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

:usage_error
echo Usage: Launch-Studio.cmd [--build-only ^| --help] 1>&2
exit /b 2

:missing_cargo
echo Cargo was not found on PATH. Install stable Rust for Windows MSVC and see README.md. 1>&2
exit /b 1

:help
echo Usage: Launch-Studio.cmd [--build-only ^| --help]
echo Builds the locked Release version of ReachinStockings Studio.
echo Starts Studio unless --build-only is given.
exit /b 0
