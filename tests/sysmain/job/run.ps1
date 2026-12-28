# SysMain, the service that preloads programs, stops with error 1168 when its list of volumes lacks C:.
# C: is in that list when Windows knows the boot volume as a device. The second boot checks that this
# changed nothing else: Windows must not install a driver for that device, or ask for a restart.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$log = "$Out\results.txt"
$boot = if (Test-Path "$job\driver.txt") { 2 } else { 1 }
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; "PASS  boot ${boot}: $name" | Out-File -Append -Encoding ascii $log }
    catch { "FAIL  boot ${boot}: $name  $(("$_" -replace '\s+', ' ').Trim())" | Out-File -Append -Encoding ascii $log }
}
function Need($ok, $why) { if (-not $ok) { throw $why } }
function Status { "$((Get-Service SysMain).Status) $((sc.exe query SysMain | Select-String 'WIN32_EXIT_CODE') -replace '\s+', ' ')" }
function Driver { "$((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs -ErrorAction SilentlyContinue).ImagePath)" }
function Property($device, $key) { (Get-PnpDeviceProperty -InstanceId $device.InstanceId -KeyName $key -ErrorAction SilentlyContinue).Data }
Add-Type -Path "$job\Volumes.cs"

Check 'the volume list has C:' {
    $missing = [Volumes]::Report($false)
    Need (-not $missing) $missing
}
Check 'Windows shows C: once' {
    $volumes = @(Get-Volume | Where-Object DriveLetter -eq 'C')
    Need ($volumes.Count -eq 1) "Get-Volume has C: $($volumes.Count) times"
    $points = @(mountvol | Select-String -SimpleMatch 'C:\')
    Need ($points.Count -eq 1) "mountvol has C: $($points.Count) times"
}
Check 'the boot volume is a working device' {
    $name = [Volumes]::SystemVolumeName()
    $device = Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -match '^(BTRFS|STORAGE\\VOLUME)\\' } |
        Where-Object { (Property $_ DEVPKEY_Device_PDOName) -eq $name }
    Need $device "no device is called $name"
    Need ($device.Status -eq 'OK') "the device is $($device.Status): $($device.Problem)"
    Need (-not (Property $device DEVPKEY_Device_IsRebootRequired)) 'the device wants a restart'
}
# Windows starts SysMain by itself after boot. That first start is the one that failed every time on btrfs.
Check 'SysMain runs after boot' {
    $deadline = (Get-Date).AddMinutes(2)
    while ((Get-Service SysMain).Status -eq 'StartPending' -and (Get-Date) -lt $deadline) { Start-Sleep 2 }
    Start-Sleep 20
    Need ((Get-Service SysMain).Status -eq 'Running') "SysMain: $(Status)"
}
[Volumes]::Report($true) | Out-File -Encoding ascii "$Out\volumes-$boot.txt"
if ($boot -eq 1) {
    foreach ($round in 1..5) {
        Check "SysMain runs after restart $round" {
            Stop-Service SysMain -Force
            Start-Service SysMain
            Start-Sleep 20
            Need ((Get-Service SysMain).Status -eq 'Running') "SysMain: $(Status)"
        }
    }
    Driver | Set-Content "$job\driver.txt"
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}
# An install for the boot volume would set the driver's service up again, with another file.
Check 'the driver is the same file as before the restart' {
    $before = "$(Get-Content "$job\driver.txt")"
    Need ((Driver) -eq $before) "the driver was $before and is now $(Driver)"
}
$failed = @(Select-String -Path $log -Pattern '^FAIL').Count
if ($failed) { throw "$failed checks failed" }
