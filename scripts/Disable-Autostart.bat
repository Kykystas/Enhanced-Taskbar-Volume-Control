@echo off
setlocal
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $dir=[Environment]::GetFolderPath('Startup'); if($env:ETVC_TEST_STARTUP_DIR){$dir=$env:ETVC_TEST_STARTUP_DIR}; $link=Join-Path $dir 'Enhanced Taskbar Volume Control.lnk'; if(Test-Path -LiteralPath $link){Remove-Item -LiteralPath $link}; if(Test-Path -LiteralPath $link){throw 'Shortcut still exists'}; Write-Host 'Autostart disabled for this Windows user.'"
if errorlevel 1 (
  echo Could not disable autostart.
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
if not defined ETVC_NO_PAUSE pause
exit /b 0
