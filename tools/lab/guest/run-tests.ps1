# Runs tests in this Windows, one after the other, and tells the host everything over the serial port.
# apps/wob/src/shared.rs makes the folder: plan.txt has a line "NAME SECONDS" for each test.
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
function Start-Part($name, $part, $seconds) {
    $info = New-Object Diagnostics.ProcessStartInfo 'powershell.exe'
    $info.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$job\one-part.ps1`" $name $part $seconds"
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    Say $name "START $part"
    $program = [Diagnostics.Process]::Start($info)
    while ($null -ne ($line = $program.StandardOutput.ReadLine())) {
        if ($line -cmatch '^\s*(FAIL|(PASS|NOTE|END)\b)') { Say $name $line.Trim() } elseif ($line.Trim()) { Say $name "NOTE $line" }
    }
}

if (Test-Path "$Out\driver.txt") { Say '-' "NOTE driver $(Get-Content "$Out\driver.txt" | Select-Object -Last 1)" }
$plan = @(Get-Content "$job\plan.txt" | ForEach-Object { , ($_ -split ' ') })
$names = $plan | ForEach-Object { $_[0] }
$before = Get-State $names
foreach ($test in $plan) {
    $name = $test[0]
    $code = [Management.Automation.Language.Parser]::ParseInput((Get-Content -Raw "$job\$name\test.ps1"), [ref]$null, [ref]$null)
    $functions = $code.FindAll({ $args[0] -is [Management.Automation.Language.FunctionDefinitionAst] }, $true).Name
    # A wrong name, such as "Chek", must not leave a check out in silence.
    $called = $code.FindAll({ $args[0] -is [Management.Automation.Language.CommandAst] }, $true) | ForEach-Object { $_.GetCommandName() }
    foreach ($function in $functions | Where-Object { 'Change', 'Check', 'Clean' -notcontains $_ -and $called -notcontains $_ }) {
        Say $name "FAIL nobody calls the function $function"
    }
    foreach ($part in 'Change', 'Check', 'Clean') {
        if ($functions -contains $part) { Start-Part $name $part $test[1] }
    }
    $after = Get-State $names
    $left = @(Compare-State $before $after)
    $left | ForEach-Object { Say $name "FAIL left behind: $_" }
    $before = $after
    Say $name "DONE $($left.Count)"
}
Say '-' 'DONE'
$port.Close()
