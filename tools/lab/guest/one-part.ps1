# Runs one part of one test, in a PowerShell of its own. A test uses these functions, and $Dir and $Seconds.
param([string]$Name, [string]$Part, [int]$Seconds)
$ErrorActionPreference = 'Stop'
$Dir = "C:\lab\$Name"
New-Item -ItemType Directory -Force $Dir | Out-Null
function Tell($what, $text) { [Console]::Out.WriteLine("$what " + ("$text" -replace '\s+', ' ').Trim()) }
. "$PSScriptRoot\words.ps1"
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
