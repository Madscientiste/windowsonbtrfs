$ErrorActionPreference='Stop'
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
 (New-Object Random 2).NextBytes($mb)
 [IO.File]::Delete($big)
 $r+=[pscustomobject]@{round=$i;create_fps=[int]$create;list_ms=[math]::Round($list,1);read_fps=[int]$read;delete_fps=[int]$del;write_MBs=[int]$wr;write_before_flush_s=[math]::Round($noflush,2);read_MBs=[int]$rd}
}
$r|Format-Table -AutoSize
"MEDIANS create $(Med $r.create_fps)/s list $(Med $r.list_ms) ms read $(Med $r.read_fps)/s delete $(Med $r.delete_fps)/s write512 $(Med $r.write_MBs) MB/s read512 $(Med $r.read_MBs) MB/s"
# Each small write waits until the disk has it.
$safe=foreach($i in 1..3){
 $fs=New-Object IO.FileStream("$root\safe.bin",[IO.FileMode]::Create,[IO.FileAccess]::Write,[IO.FileShare]::None,1)
 $fs.SetLength(64MB); $fs.Flush($true); $at=New-Object Random 4
 $w=[Diagnostics.Stopwatch]::StartNew(); $n=0
 while($w.Elapsed.TotalSeconds -lt 4){ $fs.Position=4096*$at.Next(16384); $fs.Write($buf4,0,4096); $fs.Flush($true); $n++ }
 $fs.Dispose(); [int]($n/$w.Elapsed.TotalSeconds)
}
"safe 4 KB writes median $(Med $safe)/s all: $($safe -join ' ')"
foreach($t in @(@('cmd.exe','/c exit'),@('powershell.exe','-NoProfile -Command exit'))){
 $v=foreach($i in 1..10){ $si=New-Object Diagnostics.ProcessStartInfo $t[0],$t[1]; $si.UseShellExecute=$false; $si.CreateNoWindow=$true; $w=[Diagnostics.Stopwatch]::StartNew(); $p=[Diagnostics.Process]::Start($si); $p.WaitForExit(); $w.Elapsed.TotalMilliseconds }
 "$($t[0]) median $([math]::Round((Med $v),1)) ms all: $(($v|ForEach-Object{[math]::Round($_)}) -join ' ')" }
} finally { [IO.Directory]::Delete($root,$true); "leftover: $(Test-Path $root)" }
