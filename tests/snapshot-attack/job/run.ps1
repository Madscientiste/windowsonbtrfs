param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
function Listed($taken) { (Tool list).snapshots | Where-Object name -EQ (Split-Path -Leaf $taken.path) }
function Id($taken) { (Listed $taken).id }
function Kind($taken) { (Listed $taken).kind }
# Starts a step of bob.ps1 as bob. Await waits for its end.
function Bob($step, $at) {
    # The password of an account that only lives in this VM.
    $password = (New-Object Net.NetworkCredential('bob', 'Lab-pass-1')).SecurePassword
    $user = New-Object Management.Automation.PSCredential('bob', $password)
    $line = "powershell -NoProfile -ExecutionPolicy Bypass -File C:\bob\bob.ps1 $step `"$at`" > C:\bob\$step.txt 2>&1"
    Set-Content "C:\bob\$step.cmd" "@$line" -Encoding ascii
    Start-Process cmd.exe "/c C:\bob\$step.cmd" -Credential $user -WorkingDirectory C:\bob -PassThru -WindowStyle Hidden
}
function Await($step, $process) {
    $process.WaitForExit(240000) | Out-Null
    $said = Get-Content "C:\bob\$step.txt"
    Check "bob: $step" ($said -contains "$step done")
    $said | ForEach-Object { Say "  $_" }
}
function Bob-Now($step, $at) { Await $step (Bob $step $at) }

Add-Type -Path "$job\btrfs.cs"
try {
    New-Item -ItemType Directory $folder, C:\bob | Out-Null
    Copy-Item "$job\bob.ps1", "$job\btrfs.cs" C:\bob
    icacls C:\bob /grant 'Users:(OI)(CI)M' | Out-Null
    net user bob 'Lab-pass-1' /add | Out-Null
    Copy-Item "$job\wob-snapshot.exe" $tool

    # All users may read these files, and only an administrator may delete them.
    New-Item -ItemType Directory C:\victim\deep | Out-Null
    foreach ($n in 1..20) { "$n" | Set-Content "C:\victim\$n.txt"; "$n" | Set-Content "C:\victim\deep\$n.txt" }
    icacls C:\victim /inheritance:r /grant 'Administrators:(OI)(CI)F' 'Users:(OI)(CI)RX' | Out-Null

    Bob-Now 'mark' 'C:'
    New-Item -ItemType Directory C:\bob\race | Out-Null
    Bob-Now 'many' 'C:\bob\race'
    Bob-Now 'full-link' 'C:\bob'
    # Bob is the first one to make the folder for the snapshots.
    Bob-Now 'link' 'C:\Snapshots'
    Bob-Now 'fakes' 'C:\Snapshots'
    $hold = Bob 'hold' 'C:\Snapshots'
    foreach ($n in 1..120) { if (!(Test-Path C:\bob\holds)) { Start-Sleep 1 } }
    Check 'a file that someone holds does not stop the list' ((Tool list).event -eq 'list')
    $real = Tool take 'Real'
    Check 'a real snapshot is taken' ($real.event -eq 'taken')
    Bob-Now 'locked' $real.path
    $held = [IO.File]::Open('C:\Windows\wob-snapshots.lock', 'Open', 'Read', 'None')
    Check 'a second change gives up after a minute' ((Tool take 'Waits').event -eq 'error')
    $held.Close()
    $all = (Tool list).snapshots
    Check 'the list says who made what' ((Listed $real).ours -and !@($all | Where-Object { $_.name -like '2031-*' -and $_.ours }))
    Check 'none of the fakes counts as a daily or a half deleted one' (@($all | Where-Object kind -In 'daily', 'half_deleted').Count -eq 0)
    $names = $all.name
    Check 'the list has the real one' (@($names) -match 'Real$')
    Check 'the list has nothing that leads out through a link' ($names -notcontains 'Planted')
    Check 'it is whole, also with a folder that has the name of our mark' ((Kind $real) -eq 'by_hand')

    # Nine fakes of 2031 are there.
    $day = Get-Date
    foreach ($n in 1..3) { Set-Date $day.AddDays($n) | Out-Null; Check "the daily run of day $n" ((Tool daily).event -eq 'taken') }
    icacls C:\Snapshots\Daily /grant 'Users:M' | Out-Null
    $again = Tool daily
    Check 'a daily run with nothing to take repairs the rights too' ($again.event -eq 'skipped' -and !((icacls C:\Snapshots\Daily) -match 'Users:.*M'))
    Remove-Item C:\bob\holds
    Await 'hold' $hold
    $old = (Tool list).snapshots | Where-Object kind -EQ 'daily' | Select-Object -Last 1
    $held = [IO.File]::Open("C:\Snapshots\Daily\$($old.name)\Windows\System32\ntoskrnl.exe", 'Open', 'Read', 'Read')
    Tool settings --keep 1 | Out-Null
    Set-Date $day.AddDays(4) | Out-Null
    $last = Tool daily
    $held.Close()
    $all = (Tool list).snapshots
    $daily = @($all | Where-Object kind -EQ 'daily')
    Check 'one that can not go does not stop the others, and is reported' ($last.event -eq 'error' -and $daily.Count -eq 2 -and $daily[1].id -eq $old.id)
    Check 'it leaves the fakes' (@($all.name -like '2031-*').Count -eq 9)
    Check 'the kernel behind the planted link is there' (Test-Path C:\Windows\System32\ntoskrnl.exe)

    $task = 'Windows on btrfs daily snapshot'
    Bob-Now 'task' $task
    Check 'a task that bob made does not count' (!(Tool settings).daily)

    # A program that someone moved here keeps the rights of where it was.
    Copy-Item "$job\wob-snapshot.exe" C:\bob\wob-snapshot.exe
    Remove-Item $tool
    [IO.File]::Move('C:\bob\wob-snapshot.exe', $tool)
    icacls $tool /grant 'Users:M' | Out-Null
    Check 'no daily task for a program that others can change' ((Tool settings --daily on).event -eq 'error')
    Remove-Item $tool
    Copy-Item "$job\wob-snapshot.exe" $tool
    icacls $folder /grant 'Users:M' | Out-Null
    Check 'and none in a folder that others can change' ((Tool settings --daily on).event -eq 'error')
    icacls $folder /remove:g Users | Out-Null
    $small = & $tool.ToLower() --json settings --daily on | ConvertFrom-Json
    Check 'the task is made when only administrators can, also with a path in small letters' $small.daily
    Bob-Now 'no-task' $task
    Check 'and it stays on' (Tool settings).daily

    $held = [IO.File]::Open("$($real.path)\Windows\System32\ntoskrnl.exe", 'Open', 'Read', 'Read')
    Check 'a deletion that can not start says so' ((Tool delete (Id $real)).event -eq 'error')
    $held.Close()
    Check 'then the snapshot is still whole and read-only' ((Kind $real) -eq 'by_hand' -and !(Test-Path -PathType Leaf "$($real.path)\deleted-by-wob-snapshot"))

    # The first start of a snapshot gives a copy that can change, and then it can hold a subvolume of someone.
    [IO.File]::SetAttributes($real.path, 'Directory')
    [Btrfs]::Subvolume("$($real.path)\Users", 'inside')
    'keep me' | Set-Content "$($real.path)\Users\inside\file.txt"
    $said = Tool delete (Id $real)
    Check 'a subvolume inside stops the deletion, and is named' ($said.event -eq 'error' -and $said.message -match 'Users\\inside')
    Check 'nothing is gone' ((Get-Content "$($real.path)\Users\inside\file.txt") -eq 'keep me' -and (Kind $real) -eq 'copy')
    [IO.Directory]::Delete("$($real.path)\Users\inside", $true)

    $swap = Bob 'swap' "$($real.path)\bob\race"
    Start-Sleep 5
    $said = Tool delete (Id $real)
    Await 'swap' $swap
    Check 'the files behind the link are all there' (@(Get-ChildItem C:\victim -Recurse -File).Count -eq 40)
    if ($said.event -ne 'deleted') { $said = Tool delete (Id $real) }
    Check 'the snapshot is deleted, with the files that were in a link' ($said.event -eq 'deleted' -and !(Kind $real))
    Bob-Now 'leftover' $real.path
} catch {
    Check "$_ $($_.ScriptStackTrace)" $false
}
Say 'all done'
