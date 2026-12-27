# One round of the safe-write cut test: check what the last rounds had called safe, then write until the VM is stopped.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\SafeWrites.cs" -ReferencedAssemblies System
if ((Get-Content "$job\round.txt") -eq '0') {
    [SafeWrites]::Make()
    Start-Sleep 35 # the files have to be in a full save, or the driver can't use its log for them
}
[string[]]$safe = @(Get-Content "$job\safe.txt" -ErrorAction SilentlyContinue)
[SafeWrites]::Run($safe, (Test-Path "$job\last.txt"))
