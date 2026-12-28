@echo off
setlocal
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $dir=[Environment]::GetFolderPath('Startup'); if($env:ETVC_TEST_STARTUP_DIR){$dir=$env:ETVC_TEST_STARTUP_DIR}; $link=Join-Path $dir 'Enhanced Taskbar Volume Control - Browser Edition.lnk'; if(Test-Path -LiteralPath $link){$shell=New-Object -ComObject WScript.Shell; $target=$shell.CreateShortcut($link).TargetPath; if([IO.Path]::GetFileName($target) -ne 'EnhancedTaskbarVolumeControl-Browser.exe'){throw 'Shortcut does not point to Browser Edition; nothing changed.'}; Remove-Item -LiteralPath $link}; if(Test-Path -LiteralPath $link){throw 'Shortcut still exists'}; Write-Host 'Browser Edition autostart disabled; the Standard shortcut is untouched.'"
if errorlevel 1 (
  if not defined ETVC_NO_PAUSE pause
  exit /b 1
)
if not defined ETVC_NO_PAUSE pause
exit /b 0
