# Hibernation test (see test.sh). Hibernates twice: the host lets the first resume happen and
# makes the second one fail. The host reads log.txt on the job disk each time the VM is off.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$marker = 'C:\lab\hibernating'
$file = 'C:\lab\after-resume.bin'
function Say($line) {
    Add-Content "$Out\log.txt" $line -Encoding Ascii
    # Hibernation does not save what Windows still holds back for this disk.
    Write-VolumeCache $Out.Substring(0, 1)
}
function Hash($bytes) { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-', '') }
function Content {
    $b = New-Object byte[] 20000000
    [Random]::new(7).NextBytes($b)
    , $b
}
function Hibernate {
    New-Item -ItemType File -Force $marker | Out-Null
    # "shutdown /h" only returns after the resume. The host knows whether the VM really went off.
    shutdown /h
    Start-Sleep 10
    Remove-Item $marker
}

if (Test-Path $marker) {
    # The marker is still there, so this Windows started fresh and the saved session is gone.
    Remove-Item $marker
    $same = (Test-Path $file) -and (Hash ([IO.File]::ReadAllBytes($file))) -eq (Hash (Content))
    Say "FRESH pid $PID, file $(if ($same) { 'ok' } else { 'bad' })"
    return
}

New-Item -ItemType Directory -Force C:\lab | Out-Null
# Fast Startup would turn a normal shutdown into a hibernation too.
reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
powercfg /h on
if ($LASTEXITCODE) { Say 'NO-HIBERFILE'; throw 'powercfg /h on failed' }
powercfg /h /type full
$secret = [guid]::NewGuid().ToString()
Say "HASH $(Hash ([Text.Encoding]::ASCII.GetBytes($secret))) pid $PID"
Hibernate
Say "RESUMED $secret pid $PID"
[IO.File]::WriteAllBytes($file, (Content))
Hibernate
Say 'RESUMED-AGAIN'
