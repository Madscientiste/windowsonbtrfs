# Light benchmarks on C:. Compare two VMs with the same Windows, never at the same time.
param([string]$Out)
$ErrorActionPreference = 'Stop'
# The lab starts jobs as a scheduled task. Windows gives those a low disk priority, and holds their requests back.
Add-Type 'using System; using System.Runtime.InteropServices; public class Lab { [DllImport("ntdll")] public static extern int NtSetInformationProcess(IntPtr process, int what, ref int value, int size); }'
$me = [Diagnostics.Process]::GetCurrentProcess()
$me.PriorityClass = 'Normal'
$ioPriority = 33; $normal = 2
if ([Lab]::NtSetInformationProcess($me.Handle, $ioPriority, [ref]$normal, 4)) { throw 'cannot set the disk priority' }
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$up = (Get-Date) - (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
function Result($name, $value) { "$name`t$([Math]::Round($value, 2).ToString([Globalization.CultureInfo]::InvariantCulture))" | Out-File -Append -Encoding ascii "$Out\results.tsv" }
Result 'windows start to desktop (s)' $up.TotalSeconds
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open(); $port.Write("`nDESKTOP`n"); Start-Sleep 1; $port.Close()
Start-Sleep 30 # let Windows finish its own work after the logon

$d = 'C:\lab\bench'
New-Item -ItemType Directory -Force $d | Out-Null
$tests = [ordered]@{
    'write 1 MB blocks'         = '-Su -b1M -o8 -t1 -w100'
    'read 1 MB blocks'          = '-Su -b1M -o8 -t1 -w0'
    'random 4 KB read, 1 wait'  = '-Su -b4K -o1 -t1 -r -w0'
    'random 4 KB read, 32 wait' = '-Su -b4K -o32 -t1 -r -w0'
    'random 4 KB write, 1 wait' = '-Su -b4K -o1 -t1 -r -w100'
    'random 4 KB write, 32 wait' = '-Su -b4K -o32 -t1 -r -w100'
    # -w after -S: Windows says "done" only when the data is safe on the disk.
    'safe 4 KB write, 1 wait'   = '-Suw -b4K -o1 -t1 -r -w100'
    'safe 4 KB write, 32 wait'  = '-Suw -b4K -o32 -t1 -r -w100'
    'safe 4 KB write, cached'   = '-Sbw -b4K -o1 -t1 -r -w100'
}
foreach ($t in $tests.Keys) {
    # -Su: skip Windows' own file cache, so this measures the file system. -Zr: random content.
    $text = & "$job\diskspd.exe" -c1G -L -d5 -W2 -Zr ($tests[$t] -split ' ') "$d\big.dat" | Out-String
    $text | Out-File -Append "$Out\diskspd.txt"
    $total = ([regex]::Match($text, '(?m)^total:(.*)$').Groups[1].Value -split '\|').Trim()
    if ($t -match 'MB') { Result "$t (MB/s)" ([double]$total[2] * 1.048576) } else { Result "$t (per s)" $total[3] }
}
Remove-Item "$d\big.dat"

$small = New-Object byte[] 4000
[Random]::new(1).NextBytes($small)
$paths = foreach ($i in 0..9999) { "$d\s\$($i % 50)\$i.bin" }
Result 'create 10000 small files (s)' (Measure-Command { foreach ($i in 0..49) { [void][IO.Directory]::CreateDirectory("$d\s\$i") }; foreach ($p in $paths) { [IO.File]::WriteAllBytes($p, $small) } }).TotalSeconds
Result 'read 10000 small files (s)' (Measure-Command { foreach ($p in $paths) { [void][IO.File]::ReadAllBytes($p) } }).TotalSeconds
Result 'delete 10000 small files (s)' (Measure-Command { foreach ($p in $paths) { [IO.File]::Delete($p) } }).TotalSeconds
Result 'list C:\Windows\System32 and below (s)' (Measure-Command { cmd /c 'dir /s /a C:\Windows\System32 >nul 2>nul' }).TotalSeconds
Result 'copy C:\Windows\Fonts (s)' (Measure-Command { robocopy C:\Windows\Fonts "$d\fonts" /e /r:0 /w:0 /ndl | Out-File "$Out\robocopy.txt" }).TotalSeconds
Remove-Item -Recurse -Force $d
$global:LASTEXITCODE = 0
