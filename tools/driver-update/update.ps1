# Gives this Windows another build of the btrfs driver, from its next start on. The old driver stays, for the way back.
# Usage, in PowerShell as administrator:
#   powershell -ExecutionPolicy Bypass -File update.ps1 [-From SHA256]
#   powershell -ExecutionPolicy Bypass -File update.ps1 -Undo
# It installs the btrfs.sys beside it, which must be in the SHA256SUMS beside it.
# -From stops the update when Windows uses another driver than the one with this checksum.
param([string]$From, [switch]$Undo)
$ErrorActionPreference = 'Stop'
trap { "STOPPED: $_"; exit 1 }

$key = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs'
$drivers = "$env:SystemRoot\System32\drivers"
$note = "$drivers\btrfs-update.sha256" # the old driver, then the new one. back-from-linux.sh reads it.
# Two keys that Windows forgets at a restart, but not when it hibernates: an update waits for it, or one was taken back.
$waits, $undone = 'SOFTWARE\btrfs-driver-update', 'SOFTWARE\btrfs-driver-update-undone'

function Sum($name) { (Get-FileHash "$drivers\$name").Hash.ToLower() }
# Saving the whole disk leaves out what a file still has in memory while another program holds it open.
function Save-File($name) {
    $stream = [IO.File]::Open("$drivers\$name", 'Open', 'ReadWrite', 'ReadWrite, Delete')
    $stream.Flush($true)
    $stream.Close()
}
function Save-Settings {
    $opened = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Services\btrfs')
    $opened.Flush()
    $opened.Close()
}
function Remember($what) {
    [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($what, [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree, [Microsoft.Win32.RegistryOptions]::Volatile).Close()
}
function Name-Of($path) {
    if ($path -notmatch '^(\\SystemRoot\\)?system32\\drivers\\([^\\]+)$') { throw "The driver $path is in a folder that this script does not know. Nothing was changed." }
    $name = $Matches[2]
    if (-not (Test-Path "$drivers\$name")) { throw "The driver $name is gone. Nothing was changed." }
    # Linux needs the name as the disk has it.
    (Get-ChildItem $drivers -Filter $name).Name
}

$me = New-Object Security.Principal.WindowsPrincipal ([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Open PowerShell as administrator first.' }
if (-not (Test-Path $key)) { throw 'This Windows has no btrfs driver.' }
$settings = Get-ItemProperty $key

if ($Undo) {
    if (-not $settings.PreviousImagePath) { throw 'There is no older driver to go back to. Nothing was changed.' }
    $old = Name-Of $settings.PreviousImagePath
    # An update by another tool leaves no note, and one that stopped half way leaves a note about other drivers.
    $lines = @(Get-Content $note -ErrorAction SilentlyContinue)
    $names = $lines -replace '^\S+  '
    if ("$names" -eq "$old $(Split-Path -Leaf $settings.ImagePath)" -and $lines[0] -ne "$(Sum $old)  $old") { throw "The older driver $old is damaged. Nothing was changed." }
    Remember $undone
    Set-ItemProperty $key ImagePath $settings.PreviousImagePath
    Remove-ItemProperty $key PreviousImagePath
    Save-Settings
    Remove-Item $note, "HKLM:\$waits" -ErrorAction SilentlyContinue
    "Done. Windows uses $old again after a restart."
    return
}

$file = "$PSScriptRoot\btrfs.sys"
$sum = (Get-FileHash $file).Hash.ToLower()
if ((Get-Content "$PSScriptRoot\SHA256SUMS") -notcontains "$sum  btrfs.sys") { throw 'The driver in this folder is not the one in SHA256SUMS. Copy both again. Nothing was changed.' }
$new = "btrfs-$($sum.Substring(0, 8).ToUpper()).sys"
$old = Name-Of $settings.ImagePath
# The way back must be a driver that Windows has started with.
if (Test-Path "HKLM:\$waits") { throw "Restart Windows first, so that it uses $old. Or take that update back with -Undo. Nothing was changed." }
if ($old -eq $new) {
    if ((Sum $new) -eq $sum) { 'This driver is already installed.'; return }
    throw 'Linux put the old driver back under the new name. Run this script with -Undo first. Nothing was changed.'
}
if ($From -and (Sum $old) -ne $From) { throw "This update is not for $old. Nothing was changed." }
# Windows accepts the driver that it uses now, so it accepts another one from the same signer.
$signature = Get-AuthenticodeSignature $file
if ($signature.Status -eq 'HashMismatch') { throw 'This driver is damaged: it does not fit its signature. Nothing was changed.' }
$signer = $signature.SignerCertificate.Thumbprint
if (-not $signer -or $signer -ne (Get-AuthenticodeSignature "$drivers\$old").SignerCertificate.Thumbprint) {
    throw 'This driver has another signature than the one in use, so Windows could refuse it. Nothing was changed.'
}

$there = Test-Path "$drivers\$new"
if (-not $there -or (Sum $new) -ne $sum) {
    # After an undo, this can be the driver that Windows runs until the restart.
    if ($there -and (Test-Path "HKLM:\$undone")) { throw "Restart Windows first: it may still use the file $new. Nothing was changed." }
    Copy-Item $file "$drivers\$new" -Force
}
Save-File $new
if ((Sum $new) -ne $sum) { throw 'The copy is damaged. Windows still uses the old driver.' }
[IO.File]::WriteAllText($note, "$(Sum $old)  $old`n$sum  $new`n")
Save-File (Split-Path -Leaf $note)
# The files must be on the disk before Windows looks for them.
Write-VolumeCache $env:SystemDrive[0]
Remember $waits
Set-ItemProperty $key PreviousImagePath $settings.ImagePath
Set-ItemProperty $key ImagePath "system32\drivers\$new"
Save-Settings
"Done. Old driver: $old. New driver: $new. Restart Windows now."
