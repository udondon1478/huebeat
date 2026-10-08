@echo off
setlocal
set "HUEBEAT_EXE=%~dp0target\release\app.exe"
if not exist "%HUEBEAT_EXE%" (
  echo Release app not found. Run Build-huebeat.cmd once first.
  pause
  exit /b 1
)
start "" /D "%~dp0target\release" "%HUEBEAT_EXE%"
