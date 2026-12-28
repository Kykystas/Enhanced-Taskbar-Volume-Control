param([switch]$Offline)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$oldFlags=$env:CARGO_ENCODED_RUSTFLAGS
$separator=[char]31
$flags=@("--remap-path-prefix=$root=/project")
if($env:USERPROFILE){$flags+= "--remap-path-prefix=$($env:USERPROFILE)=/home/builduser";$flags+= "--remap-path-prefix=$($env:USERPROFILE.Replace('\','/'))=/home/builduser"}
$encoded=$flags -join $separator
$env:CARGO_ENCODED_RUSTFLAGS=if($oldFlags){$oldFlags+$separator+$encoded}else{$encoded}
Push-Location $root
try {
 $argsList=@('build','--release','--locked','--features','browser-edition','--target-dir','target-browser')
 if($Offline){$argsList+= '--offline'}
 & cargo @argsList
 if($LASTEXITCODE -ne 0){throw 'Cargo build failed'}
 $dist=Join-Path $root 'dist-browser'
 New-Item -ItemType Directory -Path $dist -Force | Out-Null
 $exe=Join-Path $dist 'EnhancedTaskbarVolumeControl-Browser.exe'
 Copy-Item -LiteralPath "$root\target-browser\release\enhanced-taskbar-volume-control.exe" -Destination $exe -Force
 Copy-Item -LiteralPath "$root\target-browser\release\etvc-browser-host.exe","$root\target-browser\release\etvc-browser-register.exe" -Destination $dist -Force
 & "$PSScriptRoot\Embed-Icon.ps1" -Exe $exe -Ico "$root\assets\volume-scroll.ico"
 Copy-Item -LiteralPath "$PSScriptRoot\Register-BrowserHost.ps1","$PSScriptRoot\Register-Browser.bat","$PSScriptRoot\Unregister-Browser.bat","$PSScriptRoot\Enable-Browser-Autostart.bat","$PSScriptRoot\Disable-Browser-Autostart.bat","$root\THIRD-PARTY-NOTICES.txt","$root\LICENSE","$root\BROWSER-EDITION.md" -Destination $dist -Force
 Copy-Item -LiteralPath "$root\browser-extension" -Destination $dist -Recurse -Force
 Write-Host "Browser Edition prepared in $dist; Standard untouched"
 Get-FileHash -LiteralPath $exe,(Join-Path $dist 'etvc-browser-host.exe')
}finally{Pop-Location; $env:CARGO_ENCODED_RUSTFLAGS=$oldFlags}
