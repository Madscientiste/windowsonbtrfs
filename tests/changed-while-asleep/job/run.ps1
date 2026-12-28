# See test.sh. Hibernates once, then says on the job disk whether Windows went on or started fresh.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$marker = 'C:\lab\hibernating'
function Say($line) {
    Add-Content "$Out\log.txt" $line -Encoding Ascii
    # Hibernation does not save what Windows still holds back for this disk.
    Write-VolumeCache $Out.Substring(0, 1)
}

if (Test-Path $marker) {
    Remove-Item $marker
    Say 'FRESH'
    return
}

New-Item -ItemType Directory -Force C:\lab | Out-Null
# Fast Startup would turn a normal shutdown into a hibernation too.
reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
powercfg /h on
if ($LASTEXITCODE) { Say 'NO-HIBERFILE'; throw 'powercfg /h on failed' }
powercfg /h /type full
New-Item -ItemType File -Force $marker | Out-Null
Write-VolumeCache C

# Writes all the time, so that some of them wait while Windows sleeps.
$writer = Start-Job {
    $b = New-Object byte[] 1000000
    for ($i = 0; ; $i++) {
        [Random]::new($i).NextBytes($b)
        [IO.File]::WriteAllBytes("C:\lab\busy-$($i % 50).bin", $b)
    }
}
Start-Sleep 5
Say 'READY'
$before = Get-Date
shutdown /h
# shutdown /h can return before Windows goes down.
while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
Say 'RESUMED'
Start-Sleep 10
Stop-Job $writer
