# Writes files while another thread changes the same memory. Every block must still be readable afterwards.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force C:\lab\changing | Out-Null
Add-Type -Path "$job\ChangingMemory.cs"
$text = try { [ChangingMemory]::Run('C:\lab\changing') } catch { "FAIL $($_.Exception.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
if (@($text) -match '^FAIL') { throw ($text -join '; ') }
