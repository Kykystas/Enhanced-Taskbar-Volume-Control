@echo off
setlocal
if not exist "%~dp0etvc-browser-register.exe" (
  echo ERROR / OSHIBKA: etvc-browser-register.exe is missing.
  echo Extract the entire Browser Edition ZIP into a permanent folder.
  if "%~1"=="" pause
  exit /b 1
)
"%~dp0etvc-browser-register.exe" --unregister %*
set "RC=%ERRORLEVEL%"
if "%~1"=="" pause
exit /b %RC%