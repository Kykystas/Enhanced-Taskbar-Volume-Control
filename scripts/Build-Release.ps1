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
 $argsList=@('build','--release','--locked')
 if($Offline){$argsList+= '--offline'}
 & cargo @argsList
 if($LASTEXITCODE -ne 0){throw 'Cargo build failed'}
 $dist=Join-Path $root 'dist'
 New-Item -ItemType Directory -Path $dist -Force | Out-Null
 $exe=Join-Path $dist 'EnhancedTaskbarVolumeControl.exe'
 Copy-Item -LiteralPath "$root\target\release\enhanced-taskbar-volume-control.exe" -Destination $exe -Force
 & "$PSScriptRoot\Embed-Icon.ps1" -Exe $exe -Ico "$root\assets\volume-scroll.ico"
 Copy-Item -LiteralPath "$PSScriptRoot\Enable-Autostart.bat","$PSScriptRoot\Disable-Autostart.bat","$PSScriptRoot\Quick-start.txt","$root\THIRD-PARTY-NOTICES.txt","$root\LICENSE" -Destination $dist -Force
 Write-Host "Release prepared in $dist"
 Get-FileHash -LiteralPath $exe
}finally{Pop-Location; $env:CARGO_ENCODED_RUSTFLAGS=$oldFlags}
