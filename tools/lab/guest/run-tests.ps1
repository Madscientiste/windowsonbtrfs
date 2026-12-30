# Runs tests in this Windows, one after the other, and tells the host everything over the serial port.
# apps/wob/src/shared.rs makes the folder: plan.txt has a line "NAME NUMBER SEED" for each test. The number is its seconds.
# With power cuts it is "NAME CUTS SEED ROUND", and this script runs again after each cut.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
. "$job\state.ps1"
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
$script:number = 0
# The number shows the host when a line got lost among the messages of the driver.
function Say($name, $text) {
    $script:number++
    $port.Write("`nWOB $script:number $name $text`n")
}
function Start-Part($name, $part, $number, $seed, $round) {
    $info = New-Object Diagnostics.ProcessStartInfo 'powershell.exe'
    $info.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$job\one-part.ps1`" $name $part $number $seed $round"
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    Say $name "START $part"
    [Diagnostics.Process]::Start($info).StandardOutput
}
function Hear($name, $line) {
    if ($line -cmatch '^((PASS|FAIL|SAFE|NOTE|END) |READY$)') { Say $name $line } elseif ($line.Trim()) { Say $name "NOTE $line" }
}
function Run-Part($test, $part) {
    if ((Get-Content -Raw "$job\$($test[0])\test.ps1") -notmatch "(?m)^function $part\b") { return }
    $said = Start-Part $test[0] $part $test[1] $test[2] $test[3]
    while ($null -ne ($line = $said.ReadLine())) { Hear $test[0] $line }
}
# All the tests write at the same time, until the host cuts the power.
function Wait-Cut($tests) {
    $writers = @(foreach ($test in $tests) {
        $said = Start-Part $test[0] 'Change' $test[1] $test[2] $test[3]
        [pscustomobject]@{ Name = $test[0]; Said = $said; Next = $said.ReadLineAsync() }
    })
    while ($writers) {
        $writer = $writers[[Threading.Tasks.Task]::WaitAny([Threading.Tasks.Task[]]@($writers.Next))]
        if ($null -eq $writer.Next.Result) {
            Say $writer.Name 'FAIL it stopped before the power cut'
            $writers = @($writers | Where-Object { $_ -ne $writer })
            continue
        }
        Hear $writer.Name $writer.Next.Result
        $writer.Next = $writer.Said.ReadLineAsync()
    }
}

if (Test-Path "$Out\driver.txt") { Say '-' "NOTE driver $(Get-Content "$Out\driver.txt" | Select-Object -Last 1)" }
$plan = @(Get-Content "$job\plan.txt" | ForEach-Object { , ($_ -split ' ') })
if ($plan[0].Count -gt 3) {
    $round = [int]$plan[0][3]
    if ($round) { foreach ($test in $plan) { Run-Part $test 'Check' } }
    foreach ($test in $plan) { if ($round -ge [int]$test[1]) { Run-Part $test 'Clean'; Say $test[0] 'DONE' } }
    $writing = @($plan | Where-Object { $round -lt [int]$_[1] })
    if ($writing) { Wait-Cut $writing }
    $port.Close()
    return
}
$names = $plan | ForEach-Object { $_[0] }
$before = Get-State $names
foreach ($test in $plan) {
    $name = $test[0]
    foreach ($part in 'Change', 'Check', 'Clean') { Run-Part $test $part }
    $after = Get-State $names
    Compare-State $before $after | ForEach-Object { Say $name "FAIL left behind: $_" }
    $before = $after
    Say $name 'DONE'
}
Say '-' 'DONE'
$port.Close()
