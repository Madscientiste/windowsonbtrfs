# Asks Windows to install its boot manager for Secure Boot, as its own task does 5 minutes after a start. The
# test removed that file first, so it must be back. Then two restarts, because Windows also changes the boot list.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$n = 1 + (Get-ChildItem $Out -Filter 'state-*.txt').Count
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function State($name) {
    & {
        "== $name"
        Get-ChildItem 'S:\EFI\Microsoft\Boot\*.efi', 'S:\EFI\WindowsOnBtrfs\*', 'S:\EFI\Boot\*' -File |
            ForEach-Object { "$($_.FullName) $($_.LastWriteTime.ToString('s')) $((Get-FileHash $_.FullName).Hash)" }
        bcdedit /enum '{bootmgr}'
        bcdedit /enum firmware
    } | Out-File -Append -Encoding ascii -Width 250 "$Out\state-$n.txt"
}
mountvol S: /S
$file = 'S:\EFI\Microsoft\Boot\bootmgfw.efi'
State 'at the start'
if ($n -eq 1) {
    # An older file, so that Windows has something to replace.
    Copy-Item C:\Windows\Boot\EFI\memtest.efi $file -Force
    $old = (Get-FileHash $file).Hash
    Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot AvailableUpdates 0x100 -Type DWord
    $end = (Get-Date).AddMinutes(8)
    while ((Get-FileHash $file).Hash -eq $old -and (Get-Date) -lt $end) {
        Start-ScheduledTask -TaskPath '\Microsoft\Windows\PI\' -TaskName 'Secure-Boot-Update'
        Start-Sleep 20
    }
    "replaced: $((Get-FileHash $file).Hash -ne $old)" | Out-File -Encoding ascii "$Out\results.txt"
    State 'after the update'
}
Get-WinEvent -FilterHashtable @{LogName = 'System'; ProviderName = 'Microsoft-Windows-TPM-WMI'} -MaxEvents 15 -ErrorAction SilentlyContinue |
    Format-List TimeCreated, Id, Message | Out-File -Encoding ascii -Width 250 "$Out\events-$n.txt"
mountvol S: /D
if ($n -lt 3) { New-Item -ItemType File "$job\reboot" | Out-Null }
else { 'started 3 times' | Out-File -Append -Encoding ascii "$Out\results.txt" }
