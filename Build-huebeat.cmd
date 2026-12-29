@echo off
setlocal
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%~dp0target"
pushd "%~dp0app"
if errorlevel 1 exit /b 1
where npm.cmd >nul 2>nul
if errorlevel 1 (
  echo Install Node.js and restart this launcher.
  popd
  pause
  exit /b 1
)
where cargo.exe >nul 2>nul
if errorlevel 1 (
  echo Install Rust and Visual Studio C++ build tools first.
  popd
  pause
  exit /b 1
)
if not exist "node_modules\.bin\tauri.cmd" (
  echo Dependencies missing. Run npm ci in app once first.
  popd
  pause
  exit /b 1
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\sign.ps1 Release
if errorlevel 1 (
  echo Build failed. See the error above.
  popd
  pause
  exit /b 1
)
popd
echo Build complete. Double-click Start-huebeat.cmd to launch.
echo Installer: "%CARGO_TARGET_DIR%\release\bundle\nsis"
pause
