# Runs one part of one test, in a PowerShell of its own. A test uses these functions, and $Dir and $Seconds.
# With power cuts, $Seconds is the number of cuts, and $Round is 0 until the first one.
param([string]$Name, [string]$Part, [int]$Seconds, [int]$Round)
$ErrorActionPreference = 'Stop'
$Dir = "C:\lab\$Name"
New-Item -ItemType Directory -Force $Dir | Out-Null
$script:passed = 0
$script:failed = 0
function Tell($what, $text) { [Console]::Out.WriteLine("$what " + ("$text" -replace '\s+', ' ').Trim()) }
function Pass($text) { $script:passed++; Tell PASS $text }
function Fail($text) { $script:failed++; Tell FAIL $text }
function Note($text) { Tell NOTE $text }
# Windows said that this is safe on the disk.
function Safe($text) { Tell SAFE $text }
# Enough is on the disk, so the power may go from now on.
function Ready { [Console]::Out.WriteLine('READY') }
# Everything this test called safe before the last cut.
function Get-Safe { @(Get-Content "$PSScriptRoot\$Name\safe.txt" | Where-Object { $_ }) }
function Must($text, [scriptblock]$block) {
    try { & $block | Out-Null } catch { Fail "$text  $_"; return }
    Pass $text
}
# A part can also return its lines, such as those of a C# program. One text can hold several.
function Read-Line($text) {
    foreach ($line in "$text" -split '\r?\n' -match '\S') {
        if ($line -cmatch '^\s*(PASS\b|FAIL)\W*(.*)') { & $Matches[1] $Matches[2] } else { Note $line }
    }
}
# An error inside C# comes wrapped in another one.
try { . "$PSScriptRoot\$Name\test.ps1"; & $Part | ForEach-Object { Read-Line $_ } }
catch { Fail "$Part stopped: $($_.Exception.GetBaseException().Message)" }
Tell END "$Part $script:passed $script:failed"
