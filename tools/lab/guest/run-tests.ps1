# Runs tests in this Windows, one after the other, and tells the host everything over the serial port.
# apps/wob/src/shared.rs makes the folder: plan.txt has a line "NAME SECONDS SEED" for each test.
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
function Start-Part($name, $part, $seconds, $seed) {
    $info = New-Object Diagnostics.ProcessStartInfo 'powershell.exe'
    $info.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$job\one-part.ps1`" $name $part $seconds $seed"
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    Say $name "START $part"
    $program = [Diagnostics.Process]::Start($info)
    while ($null -ne ($line = $program.StandardOutput.ReadLine())) {
        if ($line -cmatch '^(PASS|FAIL|SAFE|NOTE|END) ') { Say $name $line } elseif ($line.Trim()) { Say $name "NOTE $line" }
    }
}

if (Test-Path "$Out\driver.txt") { Say '-' "NOTE driver $(Get-Content "$Out\driver.txt" | Select-Object -Last 1)" }
$plan = @(Get-Content "$job\plan.txt" | ForEach-Object { , ($_ -split ' ') })
$names = $plan | ForEach-Object { $_[0] }
$before = Get-State $names
foreach ($test in $plan) {
    $name = $test[0]
    $text = Get-Content -Raw "$job\$name\test.ps1"
    foreach ($part in 'Change', 'Check', 'Clean') {
        if ($text -match "(?m)^function $part\b") { Start-Part $name $part $test[1] $test[2] }
    }
    $after = Get-State $names
    Compare-State $before $after | ForEach-Object { Say $name "FAIL left behind: $_" }
    $before = $after
    Say $name 'DONE'
}
Say '-' 'DONE'
$port.Close()
