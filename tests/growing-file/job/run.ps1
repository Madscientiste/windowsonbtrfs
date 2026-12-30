param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\GrowingFile.cs"
[GrowingFile]::Run('C:\lab\growing.bin', [int](Get-Content "$job\seconds.txt")) | Out-File -Encoding ascii "$Out\results.txt"
