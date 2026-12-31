# Each line reaches the disk of the results before the next case, as a case can crash Windows.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$driver = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs'
$disk = "$driver\$((Get-Content "$job\uuid.txt").Trim())"
if ((Test-Path $driver) -and (Get-ItemProperty $disk -ErrorAction SilentlyContinue).Readonly -ne 0) {
    # The driver only reads a second disk, unless it finds this value when it starts.
    New-Item -Force $disk | Out-Null
    Set-ItemProperty $disk Readonly 0 -Type DWord
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}
Add-Type -Path "$job\BelowFile.cs"
$failed = [BelowFile]::Run('C:\lab\below', "$Out\results.txt")
if (Test-Path $driver) {
    $top = [System.IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'LABTOP' }
    if (-not $top) { throw 'the second disk has no drive letter' }
    $failed += [BelowFile]::RunTop($top.Name)
}
if ($failed) { throw "$failed cases failed" }
