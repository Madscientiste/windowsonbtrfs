# First start: makes 2000 files. Each next start: reads them back, then changes half of them and reads all again.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$dir = 'C:\lab\copies'
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
function Content($i, $round) { "file $i, round $round, " * (1 + $i % 300) }
function Count-Bad($rounds) {
    $bad = 0
    foreach ($i in 0..1999) {
        if ([IO.File]::ReadAllText("$dir\$i.txt") -ne (Content $i $rounds[$i % 2])) { $bad++ }
    }
    $bad
}
if (-not (Test-Path "$job\check.txt")) {
    New-Item -ItemType Directory $dir | Out-Null
    foreach ($i in 0..1999) { [IO.File]::WriteAllText("$dir\$i.txt", (Content $i 1)) }
    $port.Write("`nMADE`n")
    $port.Close()
    return
}
$round = [int](Get-Content "$job\check.txt")
$before = Count-Bad 1, ($round - 1)
foreach ($i in 0..1999) { if ($i % 2) { [IO.File]::WriteAllText("$dir\$i.txt", (Content $i $round)) } }
$port.Write("`nFILES $before wrong before, $(Count-Bad 1, $round) wrong after`n")
$port.Close()
