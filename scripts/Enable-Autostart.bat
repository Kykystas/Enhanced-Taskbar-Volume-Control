@echo off
setlocal
set "ETVC_EXE=%~dp0EnhancedTaskbarVolumeControl.exe"
if not exist "%ETVC_EXE%" (
  echo EnhancedTaskbarVolumeControl.exe was not found. Extract the entire ZIP first.
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $exe=(Get-Item -LiteralPath $env:ETVC_EXE).FullName; $dir=[Environment]::GetFolderPath('Startup'); if($env:ETVC_TEST_STARTUP_DIR){$dir=$env:ETVC_TEST_STARTUP_DIR}; $link=Join-Path $dir 'Enhanced Taskbar Volume Control.lnk'; $shell=New-Object -ComObject WScript.Shell; $shortcut=$shell.CreateShortcut($link); $shortcut.TargetPath=$exe; $shortcut.WorkingDirectory=Split-Path -LiteralPath $exe; $shortcut.IconLocation=$exe+',0'; $shortcut.Save(); if($shell.CreateShortcut($link).TargetPath -ne $exe){throw 'Shortcut verification failed'}; Write-Host 'Autostart enabled for this Windows user.'"
if errorlevel 1 (
  echo Could not enable autostart.
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
if not defined ETVC_NO_PAUSE pause
exit /b 0
