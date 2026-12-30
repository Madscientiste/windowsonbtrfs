# Runs one part of one test, in a PowerShell of its own. A test uses these functions, and $Dir, $Seconds and $Seed.
param([string]$Name, [string]$Part, [int]$Seconds, [int]$Seed)
$ErrorActionPreference = 'Stop'
$Dir = "C:\lab\$Name"
New-Item -ItemType Directory -Force $Dir | Out-Null
$script:passed = 0
$script:failed = 0
function Tell($what, $text) { [Console]::Out.WriteLine("$what " + ("$text" -replace '\s+', ' ').Trim()) }
function Pass($text) { $script:passed++; Tell PASS $text }
function Fail($text) { $script:failed++; Tell FAIL $text }
# Windows said that this is safe on the disk.
function Safe($text) { Tell SAFE $text }
function Note($text) { Tell NOTE $text }
# Passes when the block throws nothing.
function Must($text, [scriptblock]$block) {
    try { & $block | Out-Null } catch { Fail "$text  $_"; return }
    Pass $text
}
# A part can also return its lines, such as those of a C# program.
function Read-Line($line) {
    if ($line -cmatch '^(PASS|FAIL)\W*(.*)') { & $Matches[1] $Matches[2] } else { Note $line }
}
# An error inside C# comes wrapped in another one.
try { . "$PSScriptRoot\$Name\test.ps1"; & $Part | ForEach-Object { Read-Line $_ } }
catch { Fail "$Part stopped: $($_.Exception.GetBaseException().Message)" }
Tell END "$Part $script:passed $script:failed"
