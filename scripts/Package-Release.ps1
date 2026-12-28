[CmdletBinding()]
param(
 [string]$Version='0.2.1',
 [string]$VerifiedStandardExe,
 [string]$VerifiedBrowserExe,
 [string]$VerifiedHostExe
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$standard=Join-Path $root 'dist'
$browser=Join-Path $root 'dist-browser'
$packages=Join-Path $root 'packages-release'
if(-not(Test-Path (Join-Path $standard 'EnhancedTaskbarVolumeControl.exe')) -or -not(Test-Path (Join-Path $browser 'etvc-browser-host.exe'))){throw 'Build both editions first.'}
if([bool]$VerifiedBrowserExe -ne [bool]$VerifiedHostExe){throw 'Supply both verified executable paths, or neither.'}
if($VerifiedBrowserExe){
 # The v0.2.0 release intentionally preserves these exact real-browser QA artifacts.
 $expectedMain='81E3F43C98AB0D30D941D8C23229357F1E6EDB218D89B5D3D7B722EF19700C4E'
 $expectedHost='2C13E7FD3A6CF250CB65836380DDB7CD6124F04BE98F1279D328C24688ACCBC0'
 if($Version -notin @('0.2.0','0.2.1') -or (Get-FileHash -LiteralPath $VerifiedBrowserExe).Hash -ne $expectedMain -or (Get-FileHash -LiteralPath $VerifiedHostExe).Hash -ne $expectedHost){throw 'Verified release binary hash mismatch.'}
 if((Get-FileHash -LiteralPath (Join-Path $browser 'browser-extension\background.js')).Hash -ne '8E8F0CFAC3DDD3CB4222FBC52DF7F05BEDF7E386ECDB8150FD3F9EBBC93452E2'){throw 'Verified extension hash mismatch.'}
}
New-Item -ItemType Directory -Force $packages|Out-Null
$stage=Join-Path $root "target-browser\release-pack-$([guid]::NewGuid().ToString('N'))"
$stdStage=Join-Path $stage 'standard';$browserStage=Join-Path $stage 'browser'
foreach($dir in @($stdStage,$browserStage)){New-Item -ItemType Directory -Force $dir|Out-Null}
foreach($entry in @('EnhancedTaskbarVolumeControl.exe','Enable-Autostart.bat','Disable-Autostart.bat','Quick-start.txt','LICENSE','THIRD-PARTY-NOTICES.txt')){Copy-Item -LiteralPath (Join-Path $standard $entry) -Destination $stdStage}
foreach($entry in @('EnhancedTaskbarVolumeControl-Browser.exe','etvc-browser-host.exe','etvc-browser-register.exe','Register-Browser.bat','Unregister-Browser.bat','Register-BrowserHost.ps1','Enable-Browser-Autostart.bat','Disable-Browser-Autostart.bat','browser-extension','LICENSE','THIRD-PARTY-NOTICES.txt')){Copy-Item -LiteralPath (Join-Path $browser $entry) -Destination $browserStage -Recurse}
if($VerifiedStandardExe){if((Get-FileHash -LiteralPath $VerifiedStandardExe).Hash -ne '7245982CCDB09ABF37F4DD1E82A1D00F8A8221AB3F5021B65A3B4F5F4175ADBF'){throw 'Verified Standard hash mismatch.'};Copy-Item -LiteralPath $VerifiedStandardExe -Destination (Join-Path $stdStage 'EnhancedTaskbarVolumeControl.exe') -Force}
if($VerifiedBrowserExe){Copy-Item -LiteralPath $VerifiedBrowserExe -Destination (Join-Path $browserStage 'EnhancedTaskbarVolumeControl-Browser.exe') -Force;Copy-Item -LiteralPath $VerifiedHostExe -Destination (Join-Path $browserStage 'etvc-browser-host.exe') -Force}
foreach($doc in @('README.md','README.ru.md')){Copy-Item -LiteralPath (Join-Path $root $doc) -Destination $stdStage;Copy-Item -LiteralPath (Join-Path $root $doc) -Destination $browserStage}
foreach($doc in @('BROWSER-EDITION.md','QUICKSTART-RU.md','QA-MATRIX.md')){Copy-Item -LiteralPath (Join-Path $root $doc) -Destination $browserStage}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$plan=@(
 @{Name="Enhanced-Taskbar-Volume-Control-$Version-win-x64.zip";Folder=$stdStage;Exe='EnhancedTaskbarVolumeControl.exe'},
 @{Name="Enhanced-Taskbar-Volume-Control-Browser-Edition-$Version-win-x64.zip";Folder=$browserStage;Exe='EnhancedTaskbarVolumeControl-Browser.exe'}
)
foreach($item in $plan){
 $temp=Join-Path $stage ($item.Name+'.tmp');$dest=Join-Path $packages $item.Name
 [IO.Compression.ZipFile]::CreateFromDirectory($item.Folder,$temp,[IO.Compression.CompressionLevel]::Optimal,$false)
 $zip=[IO.Compression.ZipFile]::OpenRead($temp)
 try{
  if(-not $zip.GetEntry($item.Exe) -or -not $zip.GetEntry('README.md') -or -not $zip.GetEntry('README.ru.md')){throw 'Wrong package layout'}
  if($zip.Entries|Where-Object {$_.FullName -match 'bridge\.json|diagnostics\.log|com\.kykystas\.etvc\.browser\.json|settings-rust\.json'}){throw 'Private runtime data included'}
 }finally{$zip.Dispose()}
 Move-Item -LiteralPath $temp -Destination $dest -Force
}
$hashes=$plan|ForEach-Object{Get-FileHash -LiteralPath (Join-Path $packages $_.Name)}
[IO.File]::WriteAllLines((Join-Path $packages 'SHA256SUMS.txt'),@($hashes|ForEach-Object{"$($_.Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($_.Path))"}),[Text.UTF8Encoding]::new($false))
$hashes|Format-List