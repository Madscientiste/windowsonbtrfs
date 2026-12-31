# Each line reaches the disk of the results before the next case, as a case can crash Windows.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\BelowFile.cs"
$failed = [BelowFile]::Run('C:\lab\below', "$Out\results.txt")
if ($failed) { throw "$failed cases failed" }
