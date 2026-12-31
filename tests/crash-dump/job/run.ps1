# See test.sh. Does the steps of plan.txt one after the other, over crashes and hibernations.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$plan = @(Get-Content "$job\plan.txt")
$at = 'C:\lab\step.txt'
$seen = 'C:\lab\dumps-seen.txt'
function Say($line) {
    Add-Content "$Out\log.txt" $line -Encoding Ascii
    # Neither a crash nor hibernation saves what Windows still holds back for these disks.
    Write-VolumeCache C, $Out[0]
}
function Events($filter) { @(Get-WinEvent -FilterHashtable (@{ LogName = 'System' } + $filter) -ErrorAction SilentlyContinue) }

# Event 46 means that Windows could not get ready to write a dump.
function Refused {
    $start = (Events @{ ProviderName = 'Microsoft-Windows-Kernel-General'; Id = 12 } | Select-Object -First 1).TimeCreated
    (Events @{ Id = 46; StartTime = $start }).Count
}

# After a crash: the code of the blue screen, the small dump, and whether Windows can write one next time.
function Report($step) {
    # Windows copies the dump out of the page file after the start.
    for ($i = 0; $i -lt 45; $i++) {
        $dump = Get-ChildItem C:\Windows\Minidump\*.dmp -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -notin @(Get-Content $seen -ErrorAction SilentlyContinue) } | Select-Object -First 1
        if ($dump) { break }
        Start-Sleep 1
    }
    $refused = Refused
    if ($dump) {
        Start-Sleep 2
        Add-Content $seen $dump.Name
        Copy-Item $dump.FullName "$Out\$step.dmp"
        Say "$step dump $($dump.Length) refused $refused"
    } else { Say "$step no-dump refused $refused" }
}

function Crash {
    Add-Type -Namespace Lab -Name Native -MemberDefinition @'
[DllImport("ntdll.dll")] public static extern int RtlAdjustPrivilege(int privilege, bool on, bool thread, out bool old);
[DllImport("ntdll.dll")] public static extern int RtlSetProcessIsCritical(bool on, IntPtr old, bool check);
'@
    $old = $false
    [void][Lab.Native]::RtlAdjustPrivilege(20, $true, $false, [ref]$old)
    [void][Lab.Native]::RtlSetProcessIsCritical($true, [IntPtr]::Zero, $false)
    Stop-Process -Id $PID -Force
    Start-Sleep 600
}

New-Item -ItemType Directory -Force C:\lab | Out-Null
if (Test-Path $at) {
    # Windows started again, so the last step is over.
    $i = [int](Get-Content $at)
    if ($plan[$i] -match 'crash') { Report $i } elseif ($plan[$i] -eq 'own') { Say "$i refused $(Refused)" } else { Say "$i fresh" }
    $i++
} else {
    $i = 0
    # Fast Startup would turn a normal shutdown into a hibernation too.
    reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
}
for (; $i -lt $plan.Count; $i++) {
    Set-Content $at $i
    Say "$i begin $($plan[$i])"
    switch -Wildcard ($plan[$i]) {
        'crash' { Crash }
        'small' { Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\CrashControl CrashDumpEnabled 3 }
        'own' {
            & "$job\wob-snapshot.exe" take
            if ($LASTEXITCODE) { throw 'no snapshot' }
            New-Item "$job\reboot" | Out-Null
            return
        }
        'sleep*' {
            # A crash can lose this setting when it is new.
            powercfg /h on
            if ($LASTEXITCODE) { throw 'powercfg /h on failed' }
            powercfg /h /type full
            $before = Get-Date
            shutdown /h
            if ($LASTEXITCODE) { throw 'Windows can not hibernate' }
            # It can return before Windows goes down.
            while (((Get-Date) - $before).TotalSeconds -lt 45) { Start-Sleep 1 }
            Say "$i woken"
        }
        'work' {
            # Long after waking up, with the disk in use.
            for ($n = 0; $n -lt 60; $n++) {
                [IO.File]::WriteAllBytes("C:\lab\work-$n.bin", (New-Object byte[] 5000000))
                Start-Sleep -Milliseconds 500
            }
            Say "$i done"
        }
    }
}
