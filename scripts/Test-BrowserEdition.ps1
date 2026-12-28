[CmdletBinding()]
param([switch]$SkipNativeHostHarness)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
Push-Location $root
try{
 foreach($arguments in @(
  ,@('test','--lib','--offline')
  ,@('test','--bin','enhanced-taskbar-volume-control','--offline','--','--skip','taskbar::tests::actual_taskbar_benchmark','--skip','ui::tests::offscreen_window_keeps_handle_and_foreground','--skip','taskbar::latency_probe::app_identity_stability')
  ,@('test','--features','browser-edition','--bin','enhanced-taskbar-volume-control','browser::tests','--offline')
  ,@('test','--features','browser-edition','--bin','etvc-browser-host','--offline')
  ,@('test','--features','browser-edition','--bin','etvc-browser-register','--offline')
  ,@('check','--bin','enhanced-taskbar-volume-control','--offline')
 )){
  & cargo @arguments
  if($LASTEXITCODE){throw "Cargo test failed: $arguments"}
 }
 & node tests/browser-mock-regressions.cjs browser-extension/background.js
 if($LASTEXITCODE){throw 'JavaScript mock regressions failed'}
 if(-not $SkipNativeHostHarness){
  $exe=Join-Path $root 'dist-browser\etvc-browser-host.exe'
  if(-not(Test-Path -LiteralPath $exe)){throw 'Build Browser Edition before the native host harness, or pass -SkipNativeHostHarness'}
  $qa=Join-Path $root "target-browser\native-host-qa-$([guid]::NewGuid().ToString('N'))"
  New-Item -ItemType Directory -Force $qa|Out-Null
  # The mock parent executable is named chrome.exe only for testing process ancestry. It is not Chrome.
  & rustc --edition 2021 tests/native-host-harness.rs -o (Join-Path $qa 'chrome.exe')
  if($LASTEXITCODE){throw 'Mock browser harness compile failed'}
  Copy-Item -LiteralPath $exe -Destination $qa
  $out=Join-Path $qa 'stdout.log';$err=Join-Path $qa 'stderr.log'
  $args='"'+$qa+'" "'+(Join-Path $qa 'etvc-browser-host.exe')+'"'
  $process=Start-Process -FilePath (Join-Path $qa 'chrome.exe') -ArgumentList $args -RedirectStandardOutput $out -RedirectStandardError $err -WindowStyle Hidden -PassThru
  if(-not $process.WaitForExit(15000)){Stop-Process -Id $process.Id -Force;throw 'Native host mock harness timed out.'}
  if($process.ExitCode){Get-Content $err;throw 'Native host mock harness failed.'}
  Get-Content (Join-Path $qa 'harness.log')
  & (Join-Path $root 'tests\registration-batch-smoke.ps1')
 }
 Write-Host 'Pure Rust/JS and mock-native tests passed. Real browser QA is separate.'
}finally{Pop-Location}
