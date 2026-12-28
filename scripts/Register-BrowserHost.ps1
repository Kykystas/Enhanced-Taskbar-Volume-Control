[CmdletBinding(SupportsShouldProcess=$true)]
param(
 [Parameter(Mandatory=$true)][ValidatePattern('^[a-p]{32}$')][string]$ExtensionId,
 [Parameter(Mandatory=$true)][string]$HostExe,
 [ValidateSet('Chrome','Chrome Beta','Edge','Brave','Vivaldi','Opera','Opera GX','Yandex','Chromium')][string[]]$Browsers=@('Chrome','Chrome Beta','Edge','Brave','Vivaldi','Opera','Opera GX','Yandex'),
 [switch]$Unregister
)
$ErrorActionPreference='Stop'
$hostName='com.kykystas.etvc.browser'
$exe=(Resolve-Path -LiteralPath $HostExe -ErrorAction Stop).Path
if([IO.Path]::GetFileName($exe) -ne 'etvc-browser-host.exe'){throw 'Choose the accompanying etvc-browser-host.exe.'}
$dir=Split-Path -Parent $exe
$manifest=Join-Path $dir "$hostName.json"
$map=@{
 'Chrome'=@('Software\Google\Chrome\NativeMessagingHosts')
 'Chrome Beta'=@('Software\Google\Chrome\NativeMessagingHosts','Software\Google\Chrome Beta\NativeMessagingHosts')
 'Edge'=@('Software\Microsoft\Edge\NativeMessagingHosts')
 'Brave'=@('Software\BraveSoftware\Brave-Browser\NativeMessagingHosts','Software\Google\Chrome\NativeMessagingHosts')
 'Vivaldi'=@('Software\Vivaldi\NativeMessagingHosts','Software\Google\Chrome\NativeMessagingHosts')
 'Opera'=@('Software\Opera Software\NativeMessagingHosts','Software\Opera Software\Opera Stable\NativeMessagingHosts','Software\Google\Chrome\NativeMessagingHosts')
 'Opera GX'=@('Software\Opera Software\NativeMessagingHosts','Software\Opera Software\Opera GX Stable\NativeMessagingHosts','Software\Google\Chrome\NativeMessagingHosts')
 'Yandex'=@('Software\Yandex\YandexBrowser\NativeMessagingHosts','Software\Google\Chrome\NativeMessagingHosts')
 'Chromium'=@('Software\Chromium\NativeMessagingHosts')
}
$roots=@($Browsers | ForEach-Object {$map[$_]} | Sort-Object -Unique)
$views=@([Microsoft.Win32.RegistryView]::Registry64,[Microsoft.Win32.RegistryView]::Registry32)
function Read-HostRegistration($View,$Path){
 $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,$View)
 try{
  $k=$base.OpenSubKey($Path)
  if($null -eq $k){return [pscustomobject]@{Exists=$false;Value=$null}}
  try{return [pscustomobject]@{Exists=$true;Value=$k.GetValue('')}}finally{$k.Dispose()}
 }finally{$base.Dispose()}
}
# Validate every intended registry key before changing the host manifest or any registry entry.
$keys=@(foreach($view in $views){foreach($root in $roots){
 $path="$root\$hostName"
 $old=Read-HostRegistration $view $path
 if(-not $Unregister -and $old.Exists -and $old.Value -and [string]$old.Value -ne $manifest){throw "Existing host registration points elsewhere: HKCU\$path ($view). Nothing changed."}
 [pscustomobject]@{View=$view;Path=$path}
}})
if($Unregister){
 foreach($entry in $keys){
  $old=Read-HostRegistration $entry.View $entry.Path
  if($old.Exists -and [string]$old.Value -eq $manifest -and $PSCmdlet.ShouldProcess("HKCU\$($entry.Path)",'Remove matching host registration')){
   $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,$entry.View)
   try{$base.DeleteSubKey($entry.Path,$false)}finally{$base.Dispose()}
  }
 }
 Write-Host 'Matching Browser Edition registrations removed. Standard remains unchanged.'
 return
}
if(-not $PSCmdlet.ShouldProcess("Browser Edition host for $($Browsers -join ', ')",'Register chosen extension origin')){return}
$manifestExisted=Test-Path -LiteralPath $manifest
$backup=if($manifestExisted){[IO.File]::ReadAllBytes($manifest)}else{$null}
$changes=[Collections.Generic.List[object]]::new()
try{
 $payload=[ordered]@{
  name=$hostName
  description='Enhanced Taskbar Volume Control Browser Edition'
  path=$exe
  type='stdio'
  allowed_origins=@("chrome-extension://$ExtensionId/")
 }
 [IO.File]::WriteAllText($manifest,($payload|ConvertTo-Json -Depth 4),[Text.UTF8Encoding]::new($false))
 foreach($entry in $keys){
  $old=Read-HostRegistration $entry.View $entry.Path
  if($old.Exists -and [string]$old.Value -eq $manifest){continue}
  if($old.Exists -and $old.Value){throw 'Registry changed during registration; aborting.'}
  $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,$entry.View)
  try {
   $k=$base.CreateSubKey($entry.Path)
   try{$k.SetValue('',$manifest,[Microsoft.Win32.RegistryValueKind]::String);$changes.Add([pscustomobject]@{Entry=$entry;WasPresent=$old.Exists;Previous=$old.Value})}finally{$k.Dispose()}
  }finally{$base.Dispose()}
 }
}catch{
 # Roll back only entries installed by this invocation that still point to our manifest.
 for($i=$changes.Count-1;$i-ge 0;$i--){
  $change=$changes[$i];$entry=$change.Entry
  $current=Read-HostRegistration $entry.View $entry.Path
  if(-not $current.Exists -or [string]$current.Value -ne $manifest){continue}
  $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser,$entry.View)
  try{
   if(-not $change.WasPresent){$base.DeleteSubKey($entry.Path,$false)}
   else{
    $k=$base.OpenSubKey($entry.Path,$true);try{if($null -eq $change.Previous){$k.DeleteValue('',$false)}else{$k.SetValue('',$change.Previous,[Microsoft.Win32.RegistryValueKind]::String)}}finally{$k.Dispose()}
   }
  }finally{$base.Dispose()}
 }
 if($manifestExisted){[IO.File]::WriteAllBytes($manifest,$backup)}
 elseif(Test-Path -LiteralPath $manifest){Remove-Item -LiteralPath $manifest}
 throw
}
Write-Host "Registered only extension ID $ExtensionId. Install/enable the extension yourself in your intended browser."
