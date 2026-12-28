# Asks Windows what it got from its boot loader. Start 1: as it is. Then turns on Hyper-V and memory
# integrity, and asks again after each of the next two restarts.
param([string]$Out)
$ErrorActionPreference = 'Continue'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$n = 1 + (Get-ChildItem $Out -Filter 'report-*.txt').Count
$report = "$Out\report-$n.txt"
function Say($name, $value) { "{0,-34} {1}" -f $name, $value | Out-File -Append -Encoding utf8 $report }
Add-Type -Namespace Lab -Name Nt -MemberDefinition '[DllImport("ntdll.dll")] public static extern int NtQuerySystemInformation(int c, byte[] b, int l, out int r);'
function Ask([int]$class, [int]$size, [int]$first = 0) {
    $b = New-Object byte[] $size
    if ($first) { [BitConverter]::GetBytes($first).CopyTo($b, 0) }
    $r = 0
    $s = [Lab.Nt]::NtQuerySystemInformation($class, $b, $size, [ref]$r)
    if ($s) { return 'error 0x{0:x8}' -f $s }
    return , $b
}
function Hex($x) { if ($x -is [string]) { $x } else { [BitConverter]::ToString($x) } }
Start-Sleep 60
[System.Diagnostics.Process]::EnterDebugMode()
$m = Ask 11 1000000
if ($m -is [string]) { Say 'kernel modules' $m } else {
    $count = [BitConverter]::ToInt32($m, 0)
    $lines = for ($i = 0; $i -lt $count; $i++) {
        $o = 8 + 296 * $i
        '{0:x16} {1}' -f [BitConverter]::ToUInt64($m, $o + 16), ([Text.Encoding]::ASCII.GetString($m, $o + 40, 256) -split "`0")[0]
    }
    $lines | Out-File -Encoding utf8 "$Out\modules-$n.txt"
    $lines | Where-Object { $_ -match 'ntoskrnl|\\hal\.dll|mcupdate|hvloader|btrfs|ntfs\.sys|securekernel|\\ci\.dll|winhv' } | ForEach-Object { Say 'module' $_ }
}
$cpu = Get-ItemProperty 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0'
Say 'microcode now' (Hex $cpu.'Update Revision')
Say 'microcode before Windows' (Hex $cpu.'Previous Update Revision')
Say 'speculation control' (Hex (Ask 201 8))
Say 'kernel address shadow' (Hex (Ask 196 4))
Say 'code integrity' (Hex (Ask 103 8 8))
Say 'isolated user mode' (Hex (Ask 165 16))
Say 'DMA guard' (Hex (Ask 202 1))
$g = Get-CimInstance -Namespace root\Microsoft\Windows\DeviceGuard Win32_DeviceGuard
Say 'VBS status (2 is running)' $g.VirtualizationBasedSecurityStatus
Say 'VBS available properties' ($g.AvailableSecurityProperties -join ',')
Say 'VBS services configured' ($g.SecurityServicesConfigured -join ',')
Say 'VBS services running' ($g.SecurityServicesRunning -join ',')
$t = Get-Tpm
Say 'TPM present/ready' "$($t.TpmPresent)/$($t.TpmReady)"
Say 'measured boot logs' ((Get-ChildItem C:\Windows\Logs\MeasuredBoot -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name):$($_.Length)" }) -join ' ')
tpmtool getdeviceinformation | Out-File "$Out\tpm-$n.txt"
Copy-Item C:\Windows\Logs\MeasuredBoot "$Out\measured-$n" -Recurse -ErrorAction SilentlyContinue
$ev = Get-WinEvent -FilterHashtable @{LogName = 'System'; ProviderName = 'Microsoft-Windows-Hyper-V-Hypervisor'; StartTime = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime } -ErrorAction SilentlyContinue
$ev | ForEach-Object { Say "hypervisor event $($_.Id)" (($_.Message -split "`n")[0]) }
Get-WinEvent -FilterHashtable @{LogName = 'System'; Level = 1, 2, 3; StartTime = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime } -ErrorAction SilentlyContinue |
    ForEach-Object { "$($_.ProviderName) $($_.Id): $(($_.Message -split "`n")[0])" } | Out-File -Encoding utf8 "$Out\events-$n.txt"
if (Get-Command New-VM -ErrorAction SilentlyContinue) {
    try {
        $v = New-VM -Name probe -MemoryStartupBytes 128MB -Generation 2 -NoVHD -ErrorAction Stop
        Start-VM probe -ErrorAction Stop
        Start-Sleep 10
        Say 'Hyper-V: start an empty VM' (Get-VM probe).State
    } catch { Say 'Hyper-V: start an empty VM' "FAILED $_" }
    Stop-VM probe -TurnOff -Force -ErrorAction SilentlyContinue
    Remove-VM probe -Force -ErrorAction SilentlyContinue
}
if ($n -eq 1) {
    $r = Enable-WindowsOptionalFeature -Online -NoRestart -All -FeatureName Microsoft-Hyper-V-All, VirtualMachinePlatform, HypervisorPlatform
    Say 'turn on Hyper-V' "restart needed: $($r.RestartNeeded)"
    $k = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard'
    New-Item -Force "$k\Scenarios\HypervisorEnforcedCodeIntegrity" | Out-Null
    Set-ItemProperty $k EnableVirtualizationBasedSecurity 1 -Type DWord
    Set-ItemProperty $k RequirePlatformSecurityFeatures 0 -Type DWord
    Set-ItemProperty "$k\Scenarios\HypervisorEnforcedCodeIntegrity" Enabled 1 -Type DWord
}
bcdedit /enum '{current}' | Out-File "$Out\bcd-$n.txt"
if ($n -lt 3) { New-Item -ItemType File "$job\reboot" | Out-Null }
