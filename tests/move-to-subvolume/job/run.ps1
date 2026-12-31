# Moves files and folders into another subvolume and back, with restarts between. The driver refuses, so Windows must copy.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$work, $subvolume = 'C:\lab\move', 'C:\lab\move\subvolume'
$phase = 1 + [int](Get-Content "$job\phase.txt" -ErrorAction SilentlyContinue)
$phase | Set-Content "$job\phase.txt"
Add-Type -Path "$job\Mover.cs"

function Say($line) {
    Add-Content "$Out\results.txt" $line -Encoding Ascii
    Write-VolumeCache $Out.Substring(0, 1)
}
function Text($path) {
    try { [IO.File]::ReadAllText($path) } catch { 'gone' }
}
function Expect($what, $found, $wanted) {
    if ("$found" -eq "$wanted") { Say "PASS start $phase, ${what}: $found" } else { Say "FAIL start $phase, ${what}: $found, but wanted $wanted" }
}
function New-File($path, $text) { [IO.File]::WriteAllText($path, $text) }
function Folder($path) {
    $files = @(Get-ChildItem -Recurse -File $path -ErrorAction SilentlyContinue)
    $wrong = @($files | Where-Object { (Text $_.FullName) -ne ("$($_.BaseName) " * 5000) })
    "$($files.Count) files, $($wrong.Count) wrong, stream: $(Get-Content "$path\1.txt" -Stream extra -ErrorAction SilentlyContinue)"
}
$whole = '21 files, 0 wrong, stream: the stream'
# As a person does it in Explorer, but without its windows. It works in the background.
function Explorer($from, $to) {
    (New-Object -ComObject Shell.Application).Namespace($to).MoveHere($from, 4 + 16 + 512 + 1024)
    for ($i = 0; $i -lt 120 -and (Test-Path $from); $i++) { Start-Sleep -Milliseconds 500 }
}
# Where a file is after Explorer's delete. It stays when Windows wants to ask first.
function Recycle($path, $text) {
    New-File $path $text
    $code = "Add-Type -Path '$job\Mover.cs'; [Mover]::Recycle('$path')"
    $delete = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', $code
    if (-not $delete.WaitForExit(60000)) { $delete.Kill() }
    if ((Text $path) -eq $text) { return 'not lost, still there' }
    $bin = Get-ChildItem 'C:\$Recycle.Bin' -Force -Recurse -File -Filter '$R*' -ErrorAction SilentlyContinue
    if ($bin | Where-Object { (Text $_.FullName) -eq $text }) { 'not lost, in the Recycle Bin' } else { 'lost' }
}

switch ($phase) {
    1 {
        Add-Type -Path "$job\Marks.cs"
        New-Item -ItemType Directory "$work\folder\inner\empty", "$work\plain" | Out-Null
        1..10 | ForEach-Object { foreach ($d in 'folder', 'folder\inner') { New-File "$work\$d\$_.txt" ("$_ " * 5000) } }
        Set-Content "$work\folder\1.txt" -Stream extra 'the stream'
        New-Item -ItemType HardLink "$work\folder\inner\link\2.txt" -Value "$work\folder\2.txt" -Force | Out-Null
        foreach ($name in 'subvolume', 'whole') { [Marks]::Subvolume($work, $name) }
        New-File "$work\whole\in.txt" 'in'
        New-File "$subvolume\there.txt" 'there'
        foreach ($name in 'one', 'two', 'three', 'linked', 'plain\open') { New-File "$work\$name.txt" $name }
        New-Item -ItemType HardLink "$work\outside.txt" -Value "$work\linked.txt" | Out-Null

        # 17: the target is on another disk.
        Expect 'file' ([Mover]::Move("$work\one.txt", "$subvolume\one.txt")) 17
        Expect 'file over another' ([Mover]::Move("$work\one.txt", "$subvolume\there.txt")) 17
        Expect 'the other file' (Text "$subvolume\there.txt") 'there'
        Expect 'file by its handle' ([Mover]::MoveByHandle("$work\one.txt", "$subvolume\there.txt")) 17
        Expect 'file in a transaction' ([Mover]::MoveInTransaction("$work\one.txt", "$subvolume\there.txt")) 17
        Expect 'file with a second name' ([Mover]::Move("$work\linked.txt", "$subvolume\linked.txt")) 17
        Expect 'out of the subvolume' ([Mover]::Move("$subvolume\there.txt", "$work\there.txt")) 17
        Expect 'folder' ([Mover]::Move("$work\plain", "$subvolume\plain")) 17
        $open = [IO.File]::Open("$work\plain\open.txt", 'Open', 'ReadWrite', 'ReadWrite, Delete')
        Expect 'folder with an open file' ([Mover]::Move("$work\plain", "$subvolume\plain")) 17
        $open.Close()
        Expect 'all is as before' "$(Text "$work\one.txt") $(Text "$work\plain\open.txt") $(Text "$subvolume\there.txt")" 'one plain\open there'
        Expect 'inside the subvolume' ([Mover]::Move("$subvolume\there.txt", "$subvolume\still there.txt")) 0
        Expect 'a subvolume itself' ([Mover]::Move("$work\whole", "$subvolume\whole")) 0

        # A delete and a rename that are not on the disk yet, and then the move.
        New-File "$work\folder\gone.txt" 'gone'
        [IO.File]::Move("$work\folder\inner\10.txt", "$work\folder\inner\old name.txt")
        Write-VolumeCache C
        [IO.File]::Delete("$work\folder\gone.txt")
        [IO.File]::Move("$work\folder\inner\old name.txt", "$work\folder\inner\10.txt")
        [IO.File]::Move("$work\one.txt", "$work\renamed.txt")
        Explorer "$work\folder" $subvolume
        [IO.File]::Move("$work\renamed.txt", "$subvolume\one.txt")
        cmd /c move "$work\two.txt" "$subvolume\two.txt" | Out-Null
        [IO.File]::Move("$work\linked.txt", "$subvolume\linked.txt")
        New-File "$work\outside.txt" 'changed'
        Expect 'Recycle Bin, normal file' (Recycle "$work\bin.txt" 'bin one') 'not lost, in the Recycle Bin'
        $found = Recycle "$subvolume\bin.txt" 'bin two'
        Expect "Recycle Bin, file in the subvolume ($found)" ($found -like 'not lost*') $true
    }
    3 {
        Explorer "$subvolume\folder" $work
        [IO.File]::Move("$subvolume\one.txt", "$work\one.txt")
    }
}
$in, $from = if ($phase -lt 3) { $subvolume, $work } else { $work, $subvolume }
Expect "folder in $in" (Folder "$in\folder") $whole
Expect 'files after a move' "$(Text "$in\one.txt") $(Text "$subvolume\two.txt") $(Text "$subvolume\linked.txt") $(Text "$work\outside.txt")" 'one two linked changed'
$left = 'folder', 'one.txt' | ForEach-Object { "$from\$_" }
$left += 'renamed.txt', 'two.txt', 'linked.txt', 'whole' | ForEach-Object { "$work\$_" }
Expect 'left at the old place' (@($left | Where-Object { Test-Path $_ }).Count) 0
Expect 'the subvolume that moved' (Text "$subvolume\whole\in.txt") 'in'
# A disk that turned read-only refuses this.
Write-VolumeCache C
New-File "$work\start $phase.txt" 'new'
if ($phase -lt 4) { New-Item -ItemType File "$job\reboot" | Out-Null }
