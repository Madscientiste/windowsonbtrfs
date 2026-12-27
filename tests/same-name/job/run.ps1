# Creates the same file from several programs at once.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$d = 'C:\lab\same-name'
New-Item -ItemType Directory -Force $d | Out-Null
Add-Type -Path "$job\SameName.cs"
try { $text = "PASS $([SameName]::Run($d, [int](Get-Content "$job\seconds.txt")))" } catch { $text = "FAIL $($_.Exception.InnerException.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
