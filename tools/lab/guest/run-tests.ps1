# Runs tests in this Windows, one after the other, and tells the host everything over the serial port.
# apps/wob/src/shared.rs makes the folder: plan.txt has a line "NAME SECONDS" for each test.
# With power cuts it is "NAME CUTS ROUND", and this script runs again after each cut.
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
function Start-Part($test, $part) {
    $info = New-Object Diagnostics.ProcessStartInfo 'powershell.exe'
    $info.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$job\one-part.ps1`" $($test[0]) $part $($test[1]) $($test[2])"
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    Say $test[0] "START $part"
    [Diagnostics.Process]::Start($info).StandardOutput
}
function Hear($name, $line) {
    if ($line -cmatch '^\s*(FAIL|(PASS|SAFE|NOTE|END)\b|READY$)') { Say $name $line.Trim() } elseif ($line.Trim()) { Say $name "NOTE $line" }
}
function Run-Part($test, $part) {
    $said = Start-Part $test $part
    while ($null -ne ($line = $said.ReadLine())) { Hear $test[0] $line }
}
# The parts that a test has.
function Get-Part($name) {
    $code = [Management.Automation.Language.Parser]::ParseInput((Get-Content -Raw "$job\$name\test.ps1"), [ref]$null, [ref]$null)
    $functions = $code.FindAll({ $args[0] -is [Management.Automation.Language.FunctionDefinitionAst] }, $true).Name
    # A wrong name, such as "Chek", must not leave a check out in silence.
    $called = $code.FindAll({ $args[0] -is [Management.Automation.Language.CommandAst] }, $true) | ForEach-Object { $_.GetCommandName() }
    foreach ($function in $functions | Where-Object { 'Change', 'Check', 'Clean' -notcontains $_ -and $called -notcontains $_ }) {
        Say $name "FAIL nobody calls the function $function"
    }
    'Change', 'Check', 'Clean' | Where-Object { $functions -contains $_ }
}
# All the tests write at the same time, until the host cuts the power.
function Wait-Cut($tests) {
    $writers = @(foreach ($test in $tests) {
        $said = Start-Part $test 'Change'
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
if ($plan[0].Count -gt 2) {
    $round = [int]$plan[0][2]
    foreach ($test in $plan) {
        $parts = Get-Part $test[0]
        if ($round -and $parts -contains 'Check') { Run-Part $test 'Check' }
        if ($round -lt [int]$test[1]) { continue }
        if ($parts -contains 'Clean') { Run-Part $test 'Clean' }
        Say $test[0] 'DONE 0'
    }
    $writing = @($plan | Where-Object { $round -lt [int]$_[1] })
    if ($writing) { Wait-Cut $writing }
    $port.Close()
    return
}
$names = $plan | ForEach-Object { $_[0] }
$before = Get-State $names
foreach ($test in $plan) {
    $name = $test[0]
    foreach ($part in Get-Part $name) { Run-Part $test $part }
    $after = Get-State $names
    $left = @(Compare-State $before $after)
    $left | ForEach-Object { Say $name "FAIL left behind: $_" }
    $before = $after
    Say $name "DONE $($left.Count)"
}
Say '-' 'DONE'
$port.Close()
