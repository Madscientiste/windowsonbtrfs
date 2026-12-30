param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\NewNodes.cs"
[NewNodes]::Run('C:\lab\nodes', [int](Get-Content "$job\seconds.txt")) | Out-File -Encoding ascii "$Out\results.txt"
