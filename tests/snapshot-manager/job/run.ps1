# Three starts: the normal Windows, then a daily snapshot from the boot menu, then the Windows that was kept.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$folder = 'C:\Program Files\Windows on btrfs'
$tool = "$folder\wob-snapshot.exe"
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Check($what, $ok) { Say "$(if ($ok) { 'ok' } else { 'FAIL' }): $what" }
# Runs the tool. The last JSON line says how it ended.
function Tool {
    $lines = @(& $tool --json @args)
    if (!$lines) { return $null }
    $last = $lines[-1] | ConvertFrom-Json
    if ($last.event -eq 'error') { Say "it said: $($last.message)" }
    $last
}
function Daily { @((Tool list).snapshots | Where-Object kind -EQ 'daily') }

if (!(Test-Path "$job\first.txt")) {
    'x' | Set-Content "$job\first.txt"
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item "$job\wob-snapshot.exe" $tool
    'before' | Set-Content C:\lab\state.txt

    $new = Tool take 'By hand Daily'
    Check 'take says where the snapshot is' ($new.event -eq 'taken' -and (Test-Path "$($new.path)\Windows"))
    Check 'a second one with the same name is refused' ((Tool -n (Split-Path -Leaf $new.path)).event -eq 'error')
    Check 'a label that is no folder name is refused' ((Tool take 'a/b').event -eq 'error')
    $list = Tool list
    Check 'the list has it, and the normal Windows runs' ($list.snapshots.id -contains $new.id -and $list.runs_normal -and $list.snapshots.Count -eq 2 -and $list.snapshots[0].running)
    Check 'the Windows that runs is not deleted' ((Tool delete 5).event -eq 'error' -and (Test-Path C:\Windows))

    # Only the first daily one holds these 2 GB, so their space comes back with that one. Windows itself
    # writes some hundred MB when the clock jumps.
    $bytes = New-Object byte[] 64MB
    (New-Object Random 1).NextBytes($bytes)
    foreach ($n in 1..32) { [IO.File]::WriteAllBytes("C:\lab\big-$n.bin", $bytes) }
    Check 'the first daily run takes one' ((Tool daily).event -eq 'taken')
    Check 'the second one of that day does not' ((Tool daily).event -eq 'skipped')
    Remove-Item C:\lab\big-*.bin
    $day = Get-Date
    foreach ($n in 1..6) { Set-Date $day.AddDays($n) | Out-Null; Tool daily | Out-Null }
    Check 'seven daily ones stay' ((Daily).Count -eq 7)
    $oldest = (Daily)[-1].name
    'a later day' | Set-Content C:\lab\state.txt
    Set-Date $day.AddDays(7) | Out-Null
    $before = (Get-PSDrive C).Free
    $last = Tool daily
    $freed = (Get-PSDrive C).Free - $before
    Check 'the eighth daily run deletes the oldest one' ($last.event -eq 'deleted' -and $last.name -eq $oldest)
    Check 'seven daily ones stay again' ((Daily).Count -eq 7 -and (Daily).name -notcontains $oldest)
    Check 'the one by hand stays' (@((Tool list).snapshots | Where-Object label -EQ 'By hand Daily').Count -eq 1)
    Check "the deletion gave its space back: $freed bytes" ($freed -gt 1GB)

    Check 'the number is saved' ((Tool settings --keep 9).keep -eq 9)
    Check 'the task is made' (Tool settings --daily on).daily
    Set-Date $day.AddDays(8) | Out-Null
    Start-ScheduledTask 'Windows on btrfs daily snapshot'
    foreach ($i in 1..60) { Start-Sleep 2; if ((Daily).Count -eq 8) { break } }
    Check 'the scheduled task takes one' ((Daily).Count -eq 8)
    Check 'the task goes away' (!(Tool settings --daily off).daily)
    Say 'first done'
    return
}
$list = Tool list
if (!(Test-Path "$job\second.txt")) {
    'x' | Set-Content "$job\second.txt"
    Check 'a copy runs, and is not the normal Windows' (!$list.runs_normal -and $list.snapshots[0].running -and $list.snapshots[0].kind -eq 'copy')
    Check 'the list still has all of them' ($list.snapshots.Count -eq 11)
    Check 'a snapshot from here goes beside the others' ((Tool take 'From the copy').path -like 'C:\$Root\Snapshots\*')
    # The settings are in this key. "keep" makes it when it is not there.
    Remove-Item -Recurse HKLM:\SOFTWARE\WindowsOnBtrfs
    Check 'keep works' ((Tool keep).event -eq 'kept')
    Check 'the list knows it at once' (Tool list).runs_normal
    Check 'the number is saved after that' ((Tool settings --keep 5).keep -eq 5)
    'kept' | Set-Content C:\lab\state.txt
    Say 'second done'
    return
}
Check 'the kept Windows starts' ($list.runs_normal -and $list.snapshots[0].kind -eq 'copy' -and (Get-Content C:\lab\state.txt) -eq 'kept')
Check 'the number is still there after a restart' ((Tool settings).keep -eq 5)
$hand = $list.snapshots | Where-Object label -EQ 'By hand Daily'
$gone = Tool delete $hand.id
Check 'a snapshot can be deleted from here' ($gone.event -eq 'deleted' -and !(Test-Path "C:\`$Root\Snapshots\$($hand.name)\Windows"))
Check 'the first Windows is not deleted' ((Tool delete 5).event -eq 'error')
Say 'third done'
