@echo off
setlocal
cd /d "%~dp0"
if not exist ".venv-listen\Scripts\python.exe" (
  echo Auralis listener environment is missing: .venv-listen\Scripts\python.exe
  pause
  exit /b 1
)
fltmc >nul 2>&1
if errorlevel 1 (
  powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
  exit /b
)
".venv-listen\Scripts\python.exe" -u tools\continuous_listen.py
pause
