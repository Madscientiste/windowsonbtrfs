# Shortens files while Windows still reads ahead in them.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$d = 'C:\lab\shrink'
New-Item -ItemType Directory -Force $d | Out-Null
Add-Type -Path "$job\Shrink.cs"
try { $text = "PASS $([Shrink]::Run($d, 16, [int](Get-Content "$job\seconds.txt"))) rounds" } catch { $text = "FAIL $($_.Exception.InnerException.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
