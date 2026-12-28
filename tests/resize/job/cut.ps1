# The power cut test of a shrink (see tests/resize-cut/test.sh).
# First start: turns the page file and the other paging files off, as a shrink needs, and restarts.
# Second start: deletes the crash dump log of the first start, and restarts once more.
# Third start: writes 300 small and 12 large files, then shrinks C:. The host cuts the power while the driver moves data.
# Fourth start (job\target.txt, from the host): checks the files and the sizes, then runs the same shrink to its end.
# Lines for the host go to the serial port, because a cut can lose what Windows wrote to the job disk.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
. "$job\content.ps1"
$resize = "$job\wob-resize.exe"
$dir = 'C:\wobt\cut'
if (-not (Test-Path "$job\paging-files-off.txt")) {
    & "$job\paging-files.ps1" -On $false
    New-Item -ItemType File "$job\paging-files-off.txt", "$job\reboot" | Out-Null
    return
}
if (-not (Test-Path "$job\log-deleted.txt")) {
    Remove-Item -Force -ErrorAction SilentlyContinue C:\DumpStack.log.tmp
    New-Item -ItemType File "$job\log-deleted.txt", "$job\reboot" | Out-Null
    return
}
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.NewLine = "`n"
$port.Open()
$port.WriteLine('')
function Say($text) { $port.WriteLine($text) }
function Show { & $resize show C: --json | ConvertFrom-Json }

if (-not (Test-Path "$job\target.txt")) {
    New-Item -ItemType Directory -Force $dir | Out-Null
    for ($n = 0; $n -lt 300; $n++) {
        $b = Content $n
        $f = [IO.File]::Create("$dir\s$n.bin")
        $f.Write($b, 0, $b.Length)
        $f.Flush($true)
        $f.Close()
    }
    WriteLarge $dir
    $s = Show
    Say "BEFORE $($s.file_system) $($s.partition.size)"
    $target = [int64](Get-Content "$job\size-gib.txt") * 1GB
    Say "TARGET $target"
    # wob-resize waits there, so the host has time to cut the power right after the partition changes.
    if (Test-Path "$job\pause.txt") { $env:WOB_RESIZE_PAUSE = '3' }
    & $resize shrink C: --size $target --json 2>&1 | ForEach-Object { Say "RESIZE $_" }
    $env:WOB_RESIZE_PAUSE = $null
    Say "RESIZE-EXIT $LASTEXITCODE"
    $port.Close()
    # The host cuts the power before this.
    Start-Sleep 600
    return
}

$bad = 0
for ($n = 0; $n -lt 300; $n++) {
    try { $same = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$dir\s$n.bin")) -eq [Convert]::ToBase64String((Content $n)) }
    catch { $same = $false }
    if (-not $same) { $bad++ }
}
Say "FILES-BAD $($bad + @(BadLarge $dir).Count)"
$s = Show
Say "AFTER $($s.file_system) $($s.partition.size)"
$target = [int64](Get-Content "$job\target.txt")
& $resize shrink C: --size $target --json 2>&1 | ForEach-Object { Say "AGAIN $_" }
Say "AGAIN-EXIT $LASTEXITCODE"
$s = Show
Say "END $($s.file_system) $($s.partition.size)"
$port.Close()
