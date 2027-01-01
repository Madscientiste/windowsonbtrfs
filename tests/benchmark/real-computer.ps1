# Measures the disk of this folder in about a minute, and saves the numbers beside this file for compare.ps1.
# Usage: powershell -ExecutionPolicy Bypass -File real-computer.ps1
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
$windows=Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$system=[IO.DriveInfo]::new($PSScriptRoot.Substring(0,1)).DriveFormat
if($system -eq 'Btrfs'){
 $app=Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WindowsOnBtrfsManager -ErrorAction SilentlyContinue
 $system="btrfs $(if($app){$app.DisplayVersion}else{'without a version'})"
}
# A drive with btrfs has no letter in Windows' list of partitions, so C: is found as the disk that Windows started from.
$letter=$PSScriptRoot.Substring(0,1)
$disk=Get-Partition -DriveLetter $letter -ErrorAction SilentlyContinue|Get-Disk
if(!$disk -and "${letter}:" -eq $env:SystemDrive){ $disk=Get-Disk|Where-Object IsBoot }
# Nothing here may say whose computer it is: people put this file in public places.
$report=[ordered]@{
 system=$system
 disk=if($disk){"$(@($disk)[0].FriendlyName) ($(@($disk)[0].BusType))"}else{'unknown'}
 date=(Get-Date).ToString('yyyy-MM-dd HH:mm',[Globalization.CultureInfo]::InvariantCulture)
 plugged_in=[Windows.Forms.SystemInformation]::PowerStatus.PowerLineStatus -ne 'Offline'
 memory_integrity=(Get-CimInstance -Namespace root\Microsoft\Windows\DeviceGuard Win32_DeviceGuard).SecurityServicesRunning -contains 2
 windows="$($windows.CurrentBuild).$($windows.UBR)"
 results=[ordered]@{}
}
$results=$report.results
# Reads a file past the memory of Windows. That needs a buffer at a round address, which .NET doesn't promise.
Add-Type @'
using System; using System.ComponentModel; using System.IO; using System.Runtime.InteropServices; using Microsoft.Win32.SafeHandles;
public static class DiskRead {
 [DllImport("kernel32",SetLastError=true,CharSet=CharSet.Unicode)] static extern SafeFileHandle CreateFile(string name,uint access,uint share,IntPtr security,uint how,uint flags,IntPtr template);
 [DllImport("kernel32",SetLastError=true)] static extern bool ReadFile(SafeFileHandle file,IntPtr buffer,int length,out int got,IntPtr overlapped);
 [DllImport("kernel32")] static extern IntPtr VirtualAlloc(IntPtr address,IntPtr size,uint type,uint protect);
 static readonly IntPtr buffer=VirtualAlloc(IntPtr.Zero,(IntPtr)1048576,0x3000,4);
 public static long All(string name) {
  long all=0; int got;
  using(var file=CreateFile(name,0x80000000,1,IntPtr.Zero,3,0x20000000,IntPtr.Zero)) {
   if(file.IsInvalid) throw new Win32Exception();
   do { if(!ReadFile(file,buffer,1048576,out got,IntPtr.Zero)) throw new Win32Exception(); all+=got; } while(got>0);
  }
  return all;
 }
}
'@
$root=Join-Path $PSScriptRoot 'speedtest_tmp'
New-Item -ItemType Directory $root | Out-Null
function Med($v){ $s=@($v|Sort-Object); $n=$s.Count; if($n%2){$s[($n-1)/2]}else{($s[$n/2-1]+$s[$n/2])/2} }
$r=@()
try{
$buf4=New-Object byte[] 4096; (New-Object Random 1).NextBytes($buf4)
$mb=New-Object byte[] 1048576; (New-Object Random 2).NextBytes($mb)
foreach($i in 1..3){
 $d=Join-Path $root "r$i"; [IO.Directory]::CreateDirectory($d)|Out-Null
 $w=[Diagnostics.Stopwatch]::StartNew(); for($k=0;$k -lt 2000;$k++){[IO.File]::WriteAllBytes("$d\f$k.bin",$buf4)}; $create=2000/$w.Elapsed.TotalSeconds
 $w.Restart(); $files=[IO.Directory]::GetFiles($d); $list=$w.Elapsed.TotalMilliseconds
 $w.Restart(); foreach($f in $files){[void][IO.File]::ReadAllBytes($f)}; $read=2000/$w.Elapsed.TotalSeconds
 $w.Restart(); foreach($f in $files){[IO.File]::Delete($f)}; $del=2000/$w.Elapsed.TotalSeconds
 $big="$root\big$i.bin"
 $w.Restart(); $fs=New-Object IO.FileStream($big,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None,4096)
 for($k=0;$k -lt 512;$k++){$fs.Write($mb,0,1048576)}; $noflush=$w.Elapsed.TotalSeconds; $fs.Flush($true); $fs.Dispose(); $wr=512/$w.Elapsed.TotalSeconds
 $w.Restart(); $fs=[IO.File]::OpenRead($big); while($fs.Read($mb,0,1048576) -gt 0){}; $fs.Dispose(); $rd=512/$w.Elapsed.TotalSeconds
 $w.Restart(); if([DiskRead]::All($big) -ne 512MB){throw 'the file is not whole'}; $disk=512/$w.Elapsed.TotalSeconds
 (New-Object Random 2).NextBytes($mb)
 [IO.File]::Delete($big)
 $r+=[pscustomobject]@{round=$i;create_fps=[int]$create;list_ms=[math]::Round($list,1);read_fps=[int]$read;delete_fps=[int]$del;write_MBs=[int]$wr;write_before_flush_s=[math]::Round($noflush,2);read_MBs=[int]$rd;read_disk_MBs=[int]$disk}
}
$r|Format-Table -AutoSize
$results['create files (per s)']=Med $r.create_fps
$results['list files (ms)']=Med $r.list_ms
$results['read files (per s)']=Med $r.read_fps
$results['delete files (per s)']=Med $r.delete_fps
$results['write 512 MB (MB/s)']=Med $r.write_MBs
$results['read 512 MB (MB/s)']=Med $r.read_MBs
$results['read 512 MB from the disk (MB/s)']=Med $r.read_disk_MBs
"MEDIANS create $(Med $r.create_fps)/s list $(Med $r.list_ms) ms read $(Med $r.read_fps)/s delete $(Med $r.delete_fps)/s write512 $(Med $r.write_MBs) MB/s read512 $(Med $r.read_MBs) MB/s from the disk $(Med $r.read_disk_MBs) MB/s"
# Each small write waits until the disk has it.
$safe=foreach($i in 1..3){
 $fs=New-Object IO.FileStream("$root\safe.bin",[IO.FileMode]::Create,[IO.FileAccess]::Write,[IO.FileShare]::None,1)
 $fs.SetLength(64MB); $fs.Flush($true); $at=New-Object Random 4
 $w=[Diagnostics.Stopwatch]::StartNew(); $n=0
 while($w.Elapsed.TotalSeconds -lt 4){ $fs.Position=4096*$at.Next(16384); $fs.Write($buf4,0,4096); $fs.Flush($true); $n++ }
 $fs.Dispose(); [int]($n/$w.Elapsed.TotalSeconds)
}
$results['safe 4 KB writes (per s)']=Med $safe
"safe 4 KB writes median $(Med $safe)/s all: $($safe -join ' ')"
foreach($t in @(@('cmd.exe','/c exit'),@('powershell.exe','-NoProfile -Command exit'))){
 $v=foreach($i in 1..10){ $si=New-Object Diagnostics.ProcessStartInfo $t[0],$t[1]; $si.UseShellExecute=$false; $si.CreateNoWindow=$true; $w=[Diagnostics.Stopwatch]::StartNew(); $p=[Diagnostics.Process]::Start($si); $p.WaitForExit(); $w.Elapsed.TotalMilliseconds }
 $results["start $($t[0]) (ms)"]=[math]::Round((Med $v),1)
 "$($t[0]) median $([math]::Round((Med $v),1)) ms all: $(($v|ForEach-Object{[math]::Round($_)}) -join ' ')" }
} finally { [IO.Directory]::Delete($root,$true); "leftover: $(Test-Path $root)" }
$file=Join-Path $PSScriptRoot "speed $((Get-Date).ToString('yyyy-MM-dd HH.mm.ss',[Globalization.CultureInfo]::InvariantCulture)).json"
$report|ConvertTo-Json|Set-Content $file -Encoding UTF8
"saved: $file"
