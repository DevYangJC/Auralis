@echo off
set "RUNTIME=%~dp0runtime\auralis-0.2.0-windows-x64"
if not exist "%RUNTIME%" (
  echo Auralis runtime folder was not found: %RUNTIME%
  exit /b 1
)
type nul > "%RUNTIME%\continuous.stop"
echo Stop signal sent to Auralis.
