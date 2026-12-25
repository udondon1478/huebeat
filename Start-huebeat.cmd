@echo off
setlocal
set "HUEBEAT_TARGET=%~dp0target"
if defined CARGO_TARGET_DIR set "HUEBEAT_TARGET=%CARGO_TARGET_DIR%"
set "HUEBEAT_EXE=%HUEBEAT_TARGET%\release\app.exe"
if not exist "%HUEBEAT_EXE%" (
  echo Release app not found. Run Build-huebeat.cmd once first.
  pause
  exit /b 1
)
start "" /D "%HUEBEAT_TARGET%\release" "%HUEBEAT_EXE%"
