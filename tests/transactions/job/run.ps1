# Changes files inside transactions and checks what a commit, a rollback and a dead program leave.
# With -Die it is the program that dies in the middle.
param([string]$Out, [string]$Die)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\Txf.cs"
if ($Die) { [Txf]::Die($Die); return }
$d = 'C:\lab\transactions'
# The second btrfs volume of test.sh. A Windows that was installed on btrfs lacks the driver package
# that gives other btrfs volumes a drive letter, so it is added here. The package sets the driver's
# service up again, for the released driver: the settings of the driver under test go back right after.
function Add-SecondVolume($job, $Out) {
    $service = 'HKLM\SYSTEM\CurrentControlSet\Services\btrfs'
    if (-not (Test-Path "$job\winbtrfs\btrfs-vol.inf") -or -not (Test-Path "Registry::$service")) { return }
    # This Windows mounts other btrfs volumes read-only. The key is named after the volume, see test.sh.
    $own = "Registry::$service\5f3c1d2e-8a4b-4c6d-9e7f-0a1b2c3d4e5f"
    New-Item -Force $own | Out-Null
    Set-ItemProperty $own Readonly 0 -Type DWord
    reg export $service "$Out\service.reg" /y | Out-Null
    $cert = (Get-AuthenticodeSignature "$job\winbtrfs\btrfs.cat").SignerCertificate
    $store = [System.Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher', 'LocalMachine')
    $store.Open('ReadWrite')
    $store.Add($cert)
    $store.Close()
    # Two Windows services write a small file on each new volume, some minutes after it shows up.
    # Windows' cache then keeps that file open, and a dismounted volume stays in memory as long as
    # a file is open. So they are off for this run.
    foreach ($name in 'StorSvc', 'WSearch') {
        Set-Service $name -StartupType Disabled -ErrorAction SilentlyContinue
        Stop-Service $name -Force -ErrorAction SilentlyContinue
    }
    Get-Service StorSvc, WSearch -ErrorAction SilentlyContinue | Format-Table Name, Status, StartType |
        Out-File -Encoding ascii "$Out\services.txt"
    pnputil /add-driver "$job\winbtrfs\btrfs-vol.inf" /install | Out-File -Encoding ascii "$Out\second-volume.txt"
    cmd /c "reg import `"$Out\service.reg`" 2>&1" | Out-Null
    for ($i = 0; $i -lt 30; $i++) {
        $drive = [System.IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'TXFDATA' } | Select-Object -First 1
        if ($drive) {
            # Windows may have mounted it before it had its key, and the driver reads the key at the mount.
            fsutil volume dismount $drive.Name.TrimEnd('\') | Out-Null
            return
        }
        Start-Sleep 2
    }
}
# The undo folders in C:\$Txf, without the ones that a stopped rollback is expected to leave.
function Left($expected) {
    if (-not (Test-Path 'C:\$Txf')) { return }
    $names = @(cmd /c 'dir /a /b C:\$Txf 2>nul' | Where-Object { $_ -and $expected -notcontains "C:\`$Txf\$_" })
    "undo folders left: $($names -join ' ')"
}
if (Test-Path "$job\second.txt") {
    # The second start of Windows, which the first one asked for after it left stopped rollbacks.
    try { $text = [Txf]::AfterRestart($d) } catch { $text = "FAIL  after a restart: $($_.Exception.InnerException.Message)" }
    $text | Out-File -Encoding ascii "$Out\results2.txt"
    Left @() | Out-File -Append -Encoding ascii "$Out\results2.txt"
    return
}
if (Test-Path $d) { Remove-Item -Recurse -Force $d }
New-Item -ItemType Directory -Force $d | Out-Null
Add-SecondVolume $job $Out
[Txf]::Progress = "$Out\progress.txt"
try { $text = [Txf]::Run($d, $MyInvocation.MyCommand.Path) } catch { $text = "FAIL  $($_.Exception.InnerException.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
# Nothing of an ended transaction may stay in the undo folders.
$stopped = @([Txf]::Restart | ForEach-Object { $_.Split('|')[1] })
Left $stopped | Out-File -Append -Encoding ascii "$Out\results.txt"
if ($stopped) {
    [Txf]::Restart | Out-File -Encoding ascii "$d\restart.txt"
    # The lab's runner restarts Windows for the file "reboot", and then runs this script again.
    'x' | Out-File -Encoding ascii "$job\second.txt"
    'x' | Out-File -Encoding ascii "$job\reboot"
}
