# Moves a folder into a subvolume, and back after a restart. Each start finds the files closed, as the driver must open them itself.
# A file with one more name outside what moves must stay, and both its names with it.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$work, $subvolume = 'C:\lab\move', 'C:\lab\move\subvolume'
$folder, $moved = "$work\folder", "$subvolume\folder"
$phase = 1 + [int](Get-Content "$job\phase.txt" -ErrorAction SilentlyContinue)
$phase | Set-Content "$job\phase.txt"
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class Mover {
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileExW(string from, string to, int flags);
    // Replaces a file, and never copies. The answer is the error of Windows, or 0.
    public static int Move(string from, string to) { return MoveFileExW(from, to, 1) ? 0 : Marshal.GetLastWin32Error(); }
}
'@
function Say($line) {
    Add-Content "$Out\results.txt" $line -Encoding Ascii
    Write-VolumeCache $Out.Substring(0, 1)
}
function Text($path) {
    try { [IO.File]::ReadAllText($path) } catch { 'gone' }
}
function Check($where) {
    $files = @(Get-ChildItem -Recurse -File $where)
    $wrong = @($files | Where-Object { [IO.File]::ReadAllText($_.FullName) -ne ("$($_.BaseName) " * 5000) })
    $stream = Get-Content "$where\1.txt" -Stream extra
    $result = if ($files.Count -eq 21 -and -not $wrong -and $stream -eq 'the stream') { 'PASS' } else { 'FAIL' }
    Say "$result start $phase, ${where}: $($files.Count) of 21 files, $($wrong.Count) wrong, stream: $stream"
}
# Moves a folder with such a file, and such a file over another one. Windows must say that it is another disk (17).
function CheckLinked($set, $open) {
    foreach ($kind in 'folder', 'file') {
        $from, $to, $outside = "$work\$set-$kind", "$subvolume\$set-$kind", "$work\$set-$kind-outside.txt"
        $inside = if ($kind -eq 'folder') { "$from\linked.txt" } else { $from }
        if ($open) { $handle = [IO.File]::Open($outside, 'Open', 'ReadWrite', 'ReadWrite, Delete') }
        $refused = [Mover]::Move($from, $to)
        if ($open) { $handle.Close() }
        $old = if ($kind -eq 'file') { Text $to } else { 'old' }
        [IO.File]::WriteAllText($outside, 'new')
        $text = Text $inside
        [IO.File]::Delete($outside)
        $keep = Text "$subvolume\keep.txt"
        # With its last other name gone, it may move.
        $after = [Mover]::Move($from, $to)
        $result = if ("$refused $old $text $keep $after" -eq '17 old new keep 0') { 'PASS' } else { 'FAIL' }
        Say "$result ${set}, ${kind}: refused with $refused, replaced file: $old, other name: $text, keep.txt: $keep, then moved with $after"
    }
}
switch ($phase) {
    1 {
        Add-Type -Path "$job\Marks.cs"
        New-Item -ItemType Directory "$folder\inner\empty" | Out-Null
        1..10 | ForEach-Object { foreach ($d in $folder, "$folder\inner") { [IO.File]::WriteAllText("$d\$_.txt", "$_ " * 5000) } }
        Set-Content "$folder\1.txt" -Stream extra 'the stream'
        New-Item -ItemType HardLink "$folder\inner\link\2.txt" -Value "$folder\2.txt" -Force | Out-Null
        [Marks]::Subvolume($work, 'subvolume')
        [IO.File]::WriteAllText("$subvolume\keep.txt", 'keep')
        foreach ($set in 'open', 'after a restart') {
            New-Item -ItemType Directory "$work\$set-folder" | Out-Null
            [IO.File]::WriteAllText("$subvolume\$set-file", 'old')
            foreach ($file in "$set-folder\linked.txt", "$set-file") { [IO.File]::WriteAllText("$work\$file", 'first') }
            New-Item -ItemType HardLink "$work\$set-folder-outside.txt" -Value "$work\$set-folder\linked.txt" | Out-Null
            New-Item -ItemType HardLink "$work\$set-file-outside.txt" -Value "$work\$set-file" | Out-Null
        }
        Check $folder
        CheckLinked 'open' $true
    }
    2 {
        CheckLinked 'after a restart' $false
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
        return
    }
}
New-Item -ItemType File "$job\reboot" | Out-Null
