# Three starts: the normal Windows, then a daily snapshot from the boot menu, then the Windows that was kept.
param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
Add-Type -Path "$job\btrfs.cs"
function Daily { @((Tool list).snapshots | Where-Object kind -EQ 'daily') }
function Big($name) { @('pagefile.sys', 'hiberfil.sys', 'swapfile.sys' | Where-Object { [IO.File]::Exists("C:\Snapshots\$name\$_") }).Count }

if (!(Test-Path "$job\first.txt")) {
    'x' | Set-Content "$job\first.txt"
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item "$job\wob-snapshot.exe" $tool
    'before' | Set-Content C:\lab\state.txt
    # Fast Startup would turn a normal shutdown into a hibernation too.
    reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
    powercfg /h on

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

    Tool settings --keep 3 --weekly 2 | Out-Null
    $all = Daily
    # One each day, so the newest of a week before those three is a Sunday.
    $want = $all | Select-Object -Skip 3 | ForEach-Object { if (([datetime]$_.taken.Substring(0, 10)).DayOfWeek -eq 'Sunday') { 'week' } else { 'none' } }
    $why = $all | ForEach-Object { if ($_.kept_for) { $_.kept_for } else { 'none' } }
    Check "the list says why each one stays: $why" ("$why" -eq "day day day $want")
    Tool settings --keep 9 --weekly 0 | Out-Null
    $named = (Tool name $all[-1].id 'Stays').name
    $stays = (Tool list).snapshots | Where-Object id -EQ $all[-1].id
    Check 'a daily one with a name is like one by hand' ($stays.kind -eq 'by_hand' -and $stays.label -eq 'Stays' -and $stays.read_only -and $stays.name -eq $named -and (Daily).Count -eq 7)
    Check 'its files are still there' (Test-Path "C:\Snapshots\Daily\$named\Windows\explorer.exe")
    Check 'only a daily one gets a name' ((Tool name $new.id 'Other').event -eq 'error')

    # As this program took it before it left out the big files. With hibernation off, only this one holds that file.
    [Btrfs]::Snapshot('C:\', 'C:\Snapshots', '2026-01-02 00.00 Old')
    Check 'an old snapshot has the big files' ((Big '2026-01-02 00.00 Old') -eq 3)
    $size = (Get-Item -Force C:\hiberfil.sys).Length
    powercfg /h off
    $before = (Get-PSDrive C).Free
    Tool daily | Out-Null
    # The driver frees the space at its next save.
    foreach ($i in 1..30) { $freed = (Get-PSDrive C).Free - $before; if ($freed -gt 0.9 * $size) { break }; Start-Sleep 2 }
    Check "the daily run takes them out, and $freed bytes come back" ((Big '2026-01-02 00.00 Old') -eq 0 -and $freed -gt 0.9 * $size)
    Check 'that snapshot is read-only again' (((Tool list).snapshots | Where-Object label -EQ 'Old').read_only)
    [Btrfs]::Snapshot('C:\', 'C:\Snapshots', 'Of Linux')
    [Btrfs]::Snapshot('C:\', 'C:\Snapshots', '2026-01-02 00.00 Writable')
    attrib -r 'C:\Snapshots\2026-01-02 00.00 Writable'
    Tool daily | Out-Null
    foreach ($other in 'Of Linux', '2026-01-02 00.00 Writable') { Check "$other keeps its files" ((Big $other) -eq 2) }

    # Its name would put it first in the boot menu, and the next start picks the first one there.
    New-Item -ItemType Directory C:\bob | Out-Null
    Copy-Item "$job\plant.ps1", "$job\btrfs.cs" C:\bob
    icacls C:\bob /grant 'Users:(OI)(CI)M' | Out-Null
    net user bob 'Lab-pass-1' /add | Out-Null
    # The password of an account that only lives in this VM.
    $password = (New-Object Net.NetworkCredential('bob', 'Lab-pass-1')).SecurePassword
    $user = New-Object Management.Automation.PSCredential('bob', $password)
    Start-Process powershell.exe '-NoProfile -ExecutionPolicy Bypass -File C:\bob\plant.ps1' -Credential $user -WorkingDirectory C:\bob -WindowStyle Hidden -Wait
    Check 'a normal user made a system of their own' ([IO.File]::Exists('C:\bob\2099-01-01 00.00 Planted\Windows\System32\ntoskrnl.exe'))
    Say 'first done'
    return
}
$list = Tool list
if (!(Test-Path "$job\second.txt")) {
    'x' | Set-Content "$job\second.txt"
    Check 'a copy runs, and is not the normal Windows' (!$list.runs_normal -and $list.snapshots[0].running -and $list.snapshots[0].kind -eq 'copy')
    Check 'Windows makes its hibernation file again' ([IO.File]::Exists('C:\hiberfil.sys'))
    Check 'the list still has all of them' ($list.snapshots.Count -eq 14 -and $list.snapshots.label -contains 'Stays')
    Check 'a snapshot from here goes beside the others' ((Tool take 'From the copy').path -like 'C:\$Root\Snapshots\*')
    # A snapshot of the first Windows holds the folder of the copy that runs now.
    [Btrfs]::Snapshot('C:\$Root', 'C:\$Root\Snapshots', '2026-01-01 00.00 Of the first')
    $around = (Tool list).snapshots | Where-Object label -EQ 'Of the first'
    $said = Tool delete $around.id
    $after = (Tool list).snapshots | Where-Object id -EQ $around.id
    Check 'a snapshot around the running Windows is refused, and stays whole' ($said.event -eq 'error' -and $said.message -match 'subvolumes' -and $after.kind -eq 'by_hand')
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
