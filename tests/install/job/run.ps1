# Windows must show the Linux beside it, read there, and be refused when it writes.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$crash = 'HKLM:\SYSTEM\CurrentControlSet\Control\CrashControl'
if (-not (Test-Path C:\lab\installed-dumps.txt)) {
    # Somebody chooses another kind of crash dump, and restarts. That choice must stay.
    (Get-ItemProperty $crash).CrashDumpEnabled | Set-Content C:\lab\installed-dumps.txt
    Set-ItemProperty $crash CrashDumpEnabled 2
    Restart-Computer -Force
    Start-Sleep 600
}
& {
    "secure boot: $(try { Confirm-SecureBootUEFI } catch { 'none' })"
    "start options: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions)"
    "fast startup: $(Get-Content C:\lab\fast-startup.txt)"
    "crash dumps: $(Get-Content C:\lab\installed-dumps.txt), then $((Get-ItemProperty $crash).CrashDumpEnabled)"
    "driver object: $((Get-CimInstance Win32_SystemDriver -Filter "Name='btrfs'").StartName)"
    $links = Get-Item HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings
    foreach ($sid in $links.Property) { "linux user $($links.GetValue($sid)): $((Get-LocalUser -SID $sid).Name)" }
} | Out-File -Encoding ascii "$Out\start.txt"
$manager = 'C:\Program Files\Windows on btrfs'
function Others($at) { "others can change ${at}: $([bool]((icacls $at) -match '(Users|Everyone):.*[MFW]'))" }
# The first sign-in made these. This test did not.
& {
    "WoB Manager: $(Test-Path $manager)"
    if (Test-Path $manager) {
        $settings = & "$manager\wob-snapshot.exe" --json settings | ConvertFrom-Json
        "daily snapshots: $($settings.daily), keeps $($settings.keep), and $($settings.weekly) weekly ones"
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut('C:\ProgramData\Microsoft\Windows\Start Menu\Programs\WoB Manager.lnk')
        "start menu: $((Get-Item $link.TargetPath).Name)"
        "licence: $(Test-Path "$manager\licences\blood-LICENSE")"
        Others $manager
    }
    Others 'C:\Snapshots'
    Others 'C:\Snapshots\Daily'
} | Out-File -Encoding ascii "$Out\manager.txt"
foreach ($file in 'drivers\btrfs.sys', 'ubtrfs.dll') {
    if ((Get-Item "C:\Windows\System32\$file").IsReadOnly) { throw "$file is read-only, so nobody can update it" }
}
$linux = @(Get-CimInstance Win32_Volume | Where-Object { $_.Label -eq 'arch' -and $_.FileSystem -ne 'FAT32' })
Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File -Encoding ascii "$Out\volumes.txt"
[IO.File]::WriteAllText('C:\lab\own-disk.txt', 'x')
if ($linux.Count -gt 1) { throw "Windows sees $($linux.Count) volumes named arch" }
if ($linux.Count -eq 0) { throw 'Windows does not show the Linux disk' }
$root = $linux[0].DeviceID
$size = ([IO.FileInfo]"${root}photos").Length
if ($size -ne 200MB) { throw "photos has $size bytes" }
$stream = [IO.File]::OpenRead("${root}photos")
try { $hash = [Security.Cryptography.SHA256]::Create().ComputeHash($stream) } finally { $stream.Close() }
$wrote = try { [IO.File]::WriteAllText("${root}from-windows", 'x'); $true } catch { $false }
if ($wrote) { throw 'Windows could write to the Linux disk' }
"read $($hash.Count * 8)-bit hash of photos, and writing was refused" | Out-File -Encoding ascii "$Out\results.txt"
