@echo off
setlocal
set "ETVC_EXE=%~dp0EnhancedTaskbarVolumeControl-Browser.exe"
if not exist "%ETVC_EXE%" (
  echo Browser Edition executable not found. Extract the entire ZIP.
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $exe=(Get-Item -LiteralPath $env:ETVC_EXE).FullName; $dir=[Environment]::GetFolderPath('Startup'); if($env:ETVC_TEST_STARTUP_DIR){$dir=$env:ETVC_TEST_STARTUP_DIR}; $standard=Join-Path $dir 'Enhanced Taskbar Volume Control.lnk'; if(Test-Path -LiteralPath $standard){throw 'Standard autostart is enabled. Disable it explicitly first; nothing has changed.'}; $link=Join-Path $dir 'Enhanced Taskbar Volume Control - Browser Edition.lnk'; $shell=New-Object -ComObject WScript.Shell; if(Test-Path -LiteralPath $link){if($shell.CreateShortcut($link).TargetPath -ne $exe){throw 'A Browser Edition shortcut already points elsewhere; nothing changed.'}}; $shortcut=$shell.CreateShortcut($link); $shortcut.TargetPath=$exe; $shortcut.WorkingDirectory=Split-Path -LiteralPath $exe; $shortcut.IconLocation=$exe+',0'; $shortcut.Save(); if($shell.CreateShortcut($link).TargetPath -ne $exe){throw 'Shortcut verification failed'}; Write-Host 'Browser Edition autostart enabled for this Windows user.'"
if errorlevel 1 (
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
if not defined ETVC_NO_PAUSE pause
exit /b 0
