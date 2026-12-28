@echo off
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0app\scripts\sign.ps1" Create
pause
