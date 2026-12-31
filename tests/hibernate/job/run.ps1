# Hibernation test (see test.sh). Hibernates three times: the host cuts the power right after the
# first resume, gives the second one less memory, and hides the boot manager's settings for the third.
# The host reads each line on the serial port, and in log.txt on the job disk once the VM is off.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$marker = 'C:\lab\hibernating'
$starts = 'C:\lab\fresh-starts.txt'
$file = 'C:\lab\after-resume.bin'
function Say($line) {
    Add-Content "$Out\log.txt" $line -Encoding Ascii
    # Hibernation does not save what Windows still holds back for this disk.
    Write-VolumeCache $Out.Substring(0, 1)
    $port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
    $port.Open()
    $port.Write("`n$line`n")
    $port.BaseStream.Flush()
    $port.Close()
}
function Hash($bytes) { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-', '') }
function Content {
    $b = New-Object byte[] 20000000
    [Random]::new(7).NextBytes($b)
    , $b
}
function Hibernate {
    New-Item -ItemType File -Force $marker | Out-Null
    Write-VolumeCache C
    $before = Get-Date
    shutdown /h
    # shutdown /h can return before Windows goes down. Each hibernation keeps the VM off for over a minute.
    while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
}

if (Test-Path $marker) {
    # The marker is still there, so this Windows started fresh and the saved session is gone.
    Remove-Item $marker
    $n = 1 + [int](Get-Content $starts -ErrorAction SilentlyContinue)
    Set-Content $starts $n
    $same = (Test-Path $file) -and (Hash ([IO.File]::ReadAllBytes($file))) -eq (Hash (Content))
    Say "FRESH $n pid $PID, file $(if ($same) { 'ok' } else { 'bad' })"
    if ($n -lt 3) {
        Hibernate
        Say "RESUMED-AGAIN $n"
    }
    return
}

New-Item -ItemType Directory -Force C:\lab | Out-Null
# Fast Startup would turn a normal shutdown into a hibernation too.
reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
powercfg /h on
if ($LASTEXITCODE) { Say 'NO-HIBERFILE'; throw 'powercfg /h on failed' }
powercfg /h /type full
# Windows saves a changed setting a little later, on NTFS too. A power cut before that turns hibernation off again.
# Flush does nothing before a write through the same key.
$power = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Power', $true)
$power.SetValue('HibernateEnabled', 1, 'DWord')
$power.Flush()
$secret = [guid]::NewGuid().ToString()
Say "HASH $(Hash ([Text.Encoding]::ASCII.GetBytes($secret))) pid $PID"
Hibernate
[IO.File]::WriteAllBytes($file, (Content))
Write-VolumeCache C
Say "RESUMED $secret pid $PID"
# The host cuts the power here.
Start-Sleep 600
