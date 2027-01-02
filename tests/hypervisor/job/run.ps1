# See test.sh. step.txt is on the job's disk, which every Windows of this PC shares.
param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
$step = if (Test-Path "$job\step.txt") { [int](Get-Content "$job\step.txt") } else { 1 }
if (Test-Path "$job\began-$step") { Say "FAIL: step $step started twice"; return }
New-Item "$job\began-$step" | Out-Null
$config = 'C:\Windows\System32\config'
function Next { "$($step + 1)" | Set-Content "$job\step.txt"; Write-VolumeCache C; Write-VolumeCache $job.Substring(0, 1) }
function Restart { New-Item "$job\reboot" -Force | Out-Null; Next }
function Updater {
    $said = & "$folder\wob-update.exe" @args | Select-Object -Last 1 | ConvertFrom-Json
    Say "  wob-update $args -> $($said.event) hypervisor=$($said.hypervisor) $($said.hypervisor_why)$($said.message)"
    $said
}
# The first one is of the Linux on this disk, and the last one has our loader. "mountvol /S" follows Windows' wrong answer.
$boots = @(Get-Partition | Where-Object GptType -EQ '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}' | Sort-Object Offset)
function Open-Boot($number) { $boots[$number] | Add-PartitionAccessPath -AccessPath S: }
function Close-Boot($number) { $boots[$number] | Remove-PartitionAccessPath -AccessPath S: }
function Policy {
    Open-Boot -1
    Get-ChildItem 'S:\EFI\Microsoft\Boot\CiPolicies\Active' -ErrorAction SilentlyContinue | Where-Object Name -Like '{6D0A7F15*'
    Close-Boot -1
}

if (!(Test-Path $folder)) { New-Item -ItemType Directory $folder | Out-Null }
if ($step -eq 1) { Copy-Item "$job\wob-update.exe", "$job\wob-snapshot.exe" $folder }
$options = (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions
$loader = if ($options -match 'MSLOADER') { 'our own' } else { "Microsoft's" }
$ci = 'HKLM:\SYSTEM\CurrentControlSet\Control\CI'
$protected = Get-ItemProperty "$ci\Protected"
$choice = $protected.CustomKernelSignerLockedEnabled
$smart = (Get-ItemProperty "$ci\Policy").VerifiedAndReputablePolicyState
$guard = Get-CimInstance -Namespace root\Microsoft\Windows\DeviceGuard Win32_DeviceGuard
$boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
$log = @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational'; Id = 3077; StartTime = $boot }
$blocks = @(Get-WinEvent -FilterHashtable $log -ErrorAction SilentlyContinue)
Say "== start $step by $loader loader: owner's drivers=$choice, Smart App Control=$smart, protections=$($guard.SecurityServicesRunning -join ',')"
Check 'Secure Boot is on, and Windows blocked no driver' ((Confirm-SecureBootUEFI) -and !$blocks)
$now = Updater settings
function Expect($state, $by) { Check "it is `"$state`", and $by loader started Windows" ($now.hypervisor -eq $state -and $loader -eq $by) }

switch ($step) {
    1 {
        $env:LOADER = "$env:TEMP\new"
        New-Item -ItemType Directory $env:LOADER | Out-Null
        Copy-Item "$job\loader.efi", "$job\btrfs.efi" $env:LOADER
        $ErrorActionPreference = 'Continue'
        $said = & "$job\loader-test.exe" --ignored takes_the_key 2>&1 | Out-String
        $ErrorActionPreference = 'Stop'
        Check 'the new boot loader is in place' ($LASTEXITCODE -eq 0 -and $said -match '1 passed')
        Restart
    }
    2 {
        Expect 'off' 'our own'
        Open-Boot 0
        New-Item -ItemType Directory S:\EFI\WindowsOnBtrfs | Out-Null
        'another loader' | Set-Content S:\EFI\WindowsOnBtrfs\loader.efi
        Check 'with two boot partitions of ours, it refuses' ((Updater hypervisor on).message -match '^2 boot partitions')
        Remove-Item -Recurse S:\EFI\WindowsOnBtrfs
        Close-Boot 0
        Check 'a folder without the key changes nothing' ((Updater hypervisor on C:\Windows).message -match 'PK.key' -and !(Policy) -and
            !(Tool list).snapshots.Where({ $_.label -eq 'Before the hypervisor' }))
        Check 'it turns on, and waits for a restart' ((Updater hypervisor on).hypervisor -eq 'restart')
        Check 'the policy is in place' ((Policy).Length -gt 3000)
        Check 'Windows has a changed registry for its next start' (Test-Path "$config\SYSTEM.wob-old")
        Check 'nothing else starts before the restart' ((Updater hypervisor on).message -match 'Restart first' -and
            (Updater install 9.9.9).message -match 'Restart first')
        Check 'no key is left over' (!(Test-Path "$folder\policy"))
        Restart
    }
    3 {
        $named = (Get-ItemProperty HKLM:\SYSTEM\Setup).SystemPartition
        Check "Windows names a wrong boot partition: $named" (![IO.File]::Exists("\\?\GLOBALROOT$named\EFI\WindowsOnBtrfs\loader.efi"))
        $logs = & "$job\wob-logs.exe" --json | ConvertFrom-Json
        Check 'wob-logs finds the log of our boot loader' ($logs -and !($logs.missing -match 'our boot loader'))
        Expect 'on' "Microsoft's"
        Check 'Smart App Control is off' ($choice -eq 1 -and $smart -eq 0 -and !$now.smart_app_control)
        Updater check | Out-Null
        Check 'the copies of the registry are gone' (!(Get-ChildItem $config -Force -Filter 'SYSTEM.wob*'))
        $guard = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard'
        $integrity = "$guard\Scenarios\HypervisorEnforcedCodeIntegrity"
        if (!(Test-Path $integrity)) { New-Item -Force $integrity | Out-Null }
        Set-ItemProperty $guard EnableVirtualizationBasedSecurity 1 -Type DWord
        Set-ItemProperty $integrity Enabled 1 -Type DWord
        Enable-WindowsOptionalFeature -Online -FeatureName VirtualMachinePlatform, Microsoft-Windows-Subsystem-Linux -All -NoRestart | Out-Null
        Restart
    }
    4 {
        Expect 'on' "Microsoft's"
        Check 'memory integrity runs' ($guard.SecurityServicesRunning -contains 2)
        $before = (Tool list).snapshots | Where-Object label -EQ 'Before the hypervisor'
        Next
        Tool start $before.id | Out-Null
        Start-Sleep 300
        Say 'FAIL: the PC did not restart'
    }
    5 {
        $running = (Tool list).snapshots | Where-Object running
        Check "the snapshot from before runs: $($running.name)" ($running.name -like '*Before the hypervisor*' -and $choice -ne 1)
        Expect 'off' 'our own'
        Restart
    }
    6 {
        Expect 'on' "Microsoft's"
        Check 'it turns off, and waits for a restart' ((Updater hypervisor off).hypervisor -eq 'restart' -and !(Policy))
        Restart
    }
    7 {
        Expect 'off' 'our own'
        Check 'it turns on again' ((Updater hypervisor on).hypervisor -eq 'restart')
        Restart
    }
    8 {
        Expect 'on' "Microsoft's"
        Check 'memory integrity runs again' ($guard.SecurityServicesRunning -contains 2)
        Say 'last done'
    }
}
