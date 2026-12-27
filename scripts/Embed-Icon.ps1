param([Parameter(Mandatory=$true)][string]$Exe,[Parameter(Mandatory=$true)][string]$Ico)
$ErrorActionPreference='Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class PEIconResources {
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 public static extern IntPtr BeginUpdateResource(string file,bool deleteExisting);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 public static extern bool UpdateResource(IntPtr handle,IntPtr type,IntPtr name,ushort language,byte[] buffer,uint size);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 public static extern bool EndUpdateResource(IntPtr handle,bool discard);
}
"@
$bytes=[IO.File]::ReadAllBytes($Ico)
$count=[BitConverter]::ToUInt16($bytes,4)
if([BitConverter]::ToUInt16($bytes,0) -ne 0 -or [BitConverter]::ToUInt16($bytes,2) -ne 1 -or $count -lt 1){throw 'Invalid ICO'}
$handle=[PEIconResources]::BeginUpdateResource($Exe,$false)
if($handle -eq [IntPtr]::Zero){throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())}
$committed=$false
try {
 $group=New-Object IO.MemoryStream;$bw=New-Object IO.BinaryWriter($group)
 $bw.Write([uint16]0);$bw.Write([uint16]1);$bw.Write([uint16]$count)
 for($i=0;$i -lt $count;$i++){
  $entry=6+16*$i;$size=[BitConverter]::ToUInt32($bytes,$entry+8);$offset=[BitConverter]::ToUInt32($bytes,$entry+12);$id=[uint16](101+$i)
  if($size -eq 0 -or $offset+$size -gt $bytes.Length){throw 'ICO image out of range'}
  $image=New-Object byte[] $size;[Array]::Copy($bytes,$offset,$image,0,$size)
  if(![PEIconResources]::UpdateResource($handle,[IntPtr]3,[IntPtr]$id,0,$image,$size)){throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())}
  $bw.Write([byte[]]$bytes[$entry..($entry+11)]);$bw.Write($id)
 }
 $bw.Flush();$data=$group.ToArray();$bw.Dispose();$group.Dispose()
 if(![PEIconResources]::UpdateResource($handle,[IntPtr]14,[IntPtr]1,0,$data,[uint32]$data.Length)){throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())}
 if(![PEIconResources]::EndUpdateResource($handle,$false)){throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())}
 $committed=$true
}finally{if(!$committed){[void][PEIconResources]::EndUpdateResource($handle,$true)}}
"Embedded $count icon sizes into $Exe"
