# Moves a folder into a subvolume, and back after a restart. Each start finds the files closed, as the driver must open them itself.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$folder, $moved, $work = 'C:\lab\move\folder', 'C:\lab\move\subvolume\folder', 'C:\lab\move'
$phase = 1 + [int](Get-Content "$job\phase.txt" -ErrorAction SilentlyContinue)
$phase | Set-Content "$job\phase.txt"
function Say($line) {
    Add-Content "$Out\results.txt" $line -Encoding Ascii
    Write-VolumeCache $Out.Substring(0, 1)
}
function Check($where) {
    $files = @(Get-ChildItem -Recurse -File $where)
    $wrong = @($files | Where-Object { [IO.File]::ReadAllText($_.FullName) -ne ("$($_.BaseName) " * 5000) })
    $stream = Get-Content "$where\1.txt" -Stream extra
    $result = if ($files.Count -eq 21 -and -not $wrong -and $stream -eq 'the stream') { 'PASS' } else { 'FAIL' }
    Say "$result start $phase, ${where}: $($files.Count) of 21 files, $($wrong.Count) wrong, stream: $stream"
}
switch ($phase) {
    1 {
        Add-Type -Path "$job\Marks.cs"
        New-Item -ItemType Directory "$folder\inner\empty" | Out-Null
        1..10 | ForEach-Object { foreach ($d in $folder, "$folder\inner") { [IO.File]::WriteAllText("$d\$_.txt", "$_ " * 5000) } }
        Set-Content "$folder\1.txt" -Stream extra 'the stream'
        # One more name in the folder, and one outside it.
        New-Item -ItemType HardLink "$folder\inner\link\2.txt" -Value "$folder\2.txt" -Force | Out-Null
        New-Item -ItemType HardLink "$work\3.txt" -Value "$folder\3.txt" | Out-Null
        [Marks]::Subvolume($work, 'subvolume')
        Check $folder
    }
    2 {
        Say 'START move into the subvolume'
        [IO.Directory]::Move($folder, $moved)
        Check $moved
    }
    3 {
        Check $moved
    }
    4 {
        Say 'START move back'
        [IO.Directory]::Move($moved, $folder)
        Check $folder
    }
    5 {
        Check $folder
        $same = [IO.File]::ReadAllText("$work\3.txt") -eq ('3 ' * 5000)
        Say "$(if ($same) { 'PASS' } else { 'FAIL' }) the name outside the folder still has its content"
        return
    }
}
New-Item -ItemType File "$job\reboot" | Out-Null
