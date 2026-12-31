# Three starts: one link too many for the item, then many of them in one save, then a last look.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\ManyLinks.cs"
$start = 1 + @(Get-ChildItem "$job\start-*.txt").Count
[ManyLinks]::Start($start, 'C:\lab', "$Out\results.txt")
if ($start -lt 3) {
    $start | Set-Content "$job\start-$start.txt"
    New-Item -ItemType File "$job\reboot" | Out-Null
}
