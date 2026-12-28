[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$dist=Join-Path $root 'dist-browser'
$qa=Join-Path $root ('target-browser\Registration QA with spaces '+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $qa|Out-Null
foreach($f in 'Register-Browser.bat','Unregister-Browser.bat','etvc-browser-register.exe','etvc-browser-host.exe','browser-extension'){
 Copy-Item -LiteralPath (Join-Path $dist $f) -Destination $qa -Recurse
}
$reg=Join-Path $qa 'Register-Browser.bat';$unreg=Join-Path $qa 'Unregister-Browser.bat'
$result=& $reg --dry-run --browsers '1,8';$code=$LASTEXITCODE
if($code -ne 0 -or ($result -match 'DRY RUN HKCU').Count -ne 4 -or -not ($result -match 'pfflpmicoblhempodcdkdbhankjgnddm') -or ($result -match 'Microsoft\\Edge')){throw 'Wrong dry-run registration plan'}
Write-Host 'PASS Register-Browser.bat from path with spaces; exact Chrome/Yandex host scope'
$result=& $unreg --dry-run
if($LASTEXITCODE -ne 0 -or -not ($result -match 'DRY RUN HKCU')){throw 'Unregister dry-run failed'}
Write-Host 'PASS Unregister-Browser.bat dry-run'
$previous=$ErrorActionPreference;$ErrorActionPreference='Continue'
try{
 $null=& $reg --dry-run --browsers '9' 2>&1
 if($LASTEXITCODE -eq 0){throw 'Invalid browser accepted'}
 Write-Host 'PASS invalid selection returns nonzero'
 $manifest=Join-Path $qa 'browser-extension\manifest.json'
 $data=Get-Content -LiteralPath $manifest -Raw|ConvertFrom-Json;$data.key='AAAA'
 [IO.File]::WriteAllText($manifest,($data|ConvertTo-Json -Depth 10),[Text.UTF8Encoding]::new($false))
 $null=& $reg --dry-run --browsers '1' 2>&1
 if($LASTEXITCODE -eq 0){throw 'Tampered key accepted'}
 Write-Host 'PASS tampered extension key returns nonzero'
 $missing=Join-Path $qa 'missing helper';New-Item -ItemType Directory -Force $missing|Out-Null
 Copy-Item -LiteralPath $reg -Destination $missing
 $null=& (Join-Path $missing 'Register-Browser.bat') --dry-run 2>&1
 if($LASTEXITCODE -eq 0){throw 'Missing helper returned success'}
 Write-Host 'PASS missing helper returns nonzero'
}finally{$ErrorActionPreference=$previous}
if(Test-Path (Join-Path $qa 'com.kykystas.etvc.browser.json')){throw 'Dry-run unexpectedly wrote manifest'}
Write-Host 'PASS all dry runs left manifest absent; no browser registry keys written.'