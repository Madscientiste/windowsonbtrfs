# Four starts (see test.sh): take a snapshot, hibernate in it, change the disk from the normal Windows, and see
# whether the snapshot starts fresh.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$marker = 'C:\lab\hibernating'
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt"; Write-VolumeCache $Out.Substring(0, 1) }
$start = [int](Get-Content "$job\start.txt" -ErrorAction SilentlyContinue) + 1
$start | Set-Content "$job\start.txt"
switch ($start) {
    1 {
        reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
        powercfg /h on
        powercfg /h /type full
        'snapshot' | Set-Content C:\lab\who.txt
        Say "took $(& "$job\snapshot.exe" 'Asleep')"
        'normal' | Set-Content C:\lab\who.txt
    }
    2 {
        Say "start 2 in: $(Get-Content C:\lab\who.txt)"
        # A new hibernation file. Until then the snapshot shares the blocks of the normal Windows' file, and our
        # loader sees the session there too: it then resumes it at once, on a disk that did not change.
        powercfg /h off
        powercfg /h on
        powercfg /h /type full
        New-Item -ItemType File $marker | Out-Null
        Write-VolumeCache C
        $before = Get-Date
        shutdown /h
        while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
        Say 'WOKE UP'
    }
    3 {
        Say "start 3 in: $(Get-Content C:\lab\who.txt)"
        $bytes = New-Object byte[] 100000000
        [Random]::new(3).NextBytes($bytes)
        1..5 | ForEach-Object { [IO.File]::WriteAllBytes("C:\lab\normal-$_.bin", $bytes) }
        Write-VolumeCache C
    }
    4 { Say "start 4 in: $(Get-Content C:\lab\who.txt), fresh: $(Test-Path $marker)" }
}
