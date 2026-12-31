# See test.sh. step.txt is on the job's disk, which every Windows of this PC shares.
param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
Add-Type -Path "$job\btrfs.cs"
Add-Type -Path "$job\firmware.cs"
$step = if (Test-Path "$job\step.txt") { [int](Get-Content "$job\step.txt") } else { 0 }
# "wob-snapshot" removes a left choice, so this looks first.
$left = [Firmware]::Waits()
function Save { Write-VolumeCache C; Write-VolumeCache $job.Substring(0, 1) }
function Next { "$($step + 1)" | Set-Content "$job\step.txt"; Save }
function Restart { New-Item "$job\reboot" | Out-Null; Next }
function Tell($word) {
    $port = New-Object IO.Ports.SerialPort 'COM1', 115200
    $port.Open()
    $port.Write("`nGOBACK $word`n")
    $port.BaseStream.Flush()
    $port.Close()
}
function CheckNormal($after) { Check "after $after, the normal Windows runs, and no choice is left" (!$left -and (Tool list).runs_normal) }
# Something with a Windows kernel in it, and nothing else.
function Shell($name) {
    [Btrfs]::Subvolume('C:\Snapshots', $name)
    New-Item -ItemType Directory "C:\Snapshots\$name\Windows\System32" | Out-Null
    Copy-Item C:\Windows\System32\ntoskrnl.exe "C:\Snapshots\$name\Windows\System32"
    ((Tool list).snapshots | Where-Object name -EQ $name).id
}

# A restart that nobody asked for would start this step again, for ever.
if (Test-Path "$job\began-$step") {
    Check "step $step runs only once" $false
    return
}
New-Item "$job\began-$step" | Out-Null
Save

switch ($step) {
    0 {
        New-Item -ItemType Directory $folder, C:\lab\go-back, C:\bob | Out-Null
        Copy-Item "$job\wob-snapshot.exe" $tool
        'before' | Set-Content C:\lab\go-back\state.txt
        (Tool take 'Good').id | Set-Content "$job\good.txt"
        'after' | Set-Content C:\lab\go-back\state.txt
        Shell '2026-01-02 00.00 Broken' | Set-Content "$job\broken.txt"
        $list = Tool list
        Check "the boot loader says what it can do: $($list.loader)" ($list.can_start_once -and $list.loader)
        Check 'the Windows that runs is refused' ((Tool start 5).event -eq 'error' -and ![Firmware]::Waits())

        Copy-Item "$job\firmware.cs", $tool C:\bob
        icacls C:\bob /grant 'Users:(OI)(CI)M' | Out-Null
        net user bob 'Lab-pass-1' /add | Out-Null
        # The password of an account that only lives in this VM.
        $password = (New-Object Net.NetworkCredential('bob', 'Lab-pass-1')).SecurePassword
        $user = New-Object Management.Automation.PSCredential('bob', $password)
        $try = "Add-Type -Path C:\bob\firmware.cs; [Firmware]::WriteAsUser(); C:\bob\wob-snapshot.exe --json start $(Get-Content "$job\good.txt")"
        Set-Content C:\bob\try.cmd "@powershell -NoProfile -Command `"$try`" > C:\bob\try.txt 2>&1" -Encoding ascii
        Start-Process cmd.exe '/c C:\bob\try.cmd' -Credential $user -WorkingDirectory C:\bob -WindowStyle Hidden -Wait
        $said = @(Get-Content C:\bob\try.txt)
        Check "a normal user can't leave a choice: $said" ($said[0] -eq '1314' -and $said[-1] -match '"error"' -and ![Firmware]::Waits())

        Check 'a damaged choice is written' ([Firmware]::Write(9, (Get-Content "$job\good.txt")))
        Restart
    }
    1 {
        CheckNormal 'a damaged choice'
        $gone = Shell '2026-01-01 00.00 Gone'
        Tool delete $gone | Out-Null
        Check 'the choice of a deleted snapshot is written' ([Firmware]::Write(1, $gone))
        Restart
    }
    2 {
        CheckNormal 'the choice of a deleted snapshot'
        $good = Get-Content "$job\good.txt"

        # Windows ends this script last, the program with unsaved work before it, and "wob-snapshot" first.
        [Firmware]::EndAt(0x100)
        $busy = Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File $job\busy.ps1" -PassThru
        Start-Sleep 8
        Tell 'blocked'
        $said = Tool start $good --wait 45
        # Windows has ended "wob-snapshot" by now. The user presses Escape 20 seconds after the word.
        Start-Sleep 40
        Check 'Windows did not restart, and the program with unsaved work still runs' ($said -and !$busy.HasExited)
        Say "  a choice was left: $([Firmware]::Waits()), and the last word was: $($said.event)"
        Tool list | Out-Null
        Check 'after a restart that was cancelled, no choice is left' (![Firmware]::Waits())
        Stop-Process $busy
        # Without the Escape, Windows would restart now.
        Start-Sleep 20
        Say 'ok: Windows still runs when that program is closed'

        powercfg /h on
        # At the lock screen, Windows ignores a restart that a program asks for. So don't lock after waking.
        foreach ($kind in 'ac', 'dc') { powercfg "/set${kind}valueindex" scheme_current sub_none consolelock 0 }
        powercfg /setactive scheme_current
        Check 'a choice waits while Windows hibernates' ([Firmware]::Write(1, $good))
        Say 'asleep done'
        Save
        $before = Get-Date
        shutdown /h
        # It can return before Windows goes down. The host checks the disk before the next start.
        while (((Get-Date) - $before).TotalSeconds -lt 30) { Start-Sleep 1 }
        Check 'Windows wakes with its programs, and no choice is left' (![Firmware]::Waits() -and $good)

        'waits' | Set-Content C:\lab\go-back\waits.txt
        [Firmware]::MoveLater('C:\lab\go-back\waits.txt', 'C:\lab\go-back\moved.txt')
        Check 'the list says that something waits for a restart' (Tool list).restart_waits
        Next
        Tool start $good | Out-Null
        Start-Sleep 600
    }
    3 {
        $list = Tool list
        Check 'the snapshot starts, and its choice is used up' (!$left -and !$list.runs_normal -and $list.snapshots[0].running)
        Check 'its files are the old ones' ((Get-Content C:\lab\go-back\state.txt) -eq 'before')
        Restart
    }
    4 {
        CheckNormal 'the snapshot'
        Check 'its files are the new ones' ((Get-Content C:\lab\go-back\state.txt) -eq 'after')
        Check 'what waited for a restart is done' (Test-Path C:\lab\go-back\moved.txt)
        Next
        Tell 'broken'
        Tool start (Get-Content "$job\broken.txt") | Out-Null
        Start-Sleep 600
    }
    5 {
        CheckNormal "a snapshot that can't start"
        Say 'last done'
    }
}
