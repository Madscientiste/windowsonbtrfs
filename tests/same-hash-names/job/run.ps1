# The first start makes the names, and the second one looks at what the disk kept.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\SameHash.cs", "$job\SameHashLinks.cs"
if (-not (Test-Path "$job\again.txt")) {
    [SameHash]::Fill('C:\lab') | Out-File -Encoding ascii "$Out\results.txt"
    'again' | Set-Content "$job\again.txt"
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}
[SameHash]::Look('C:\lab') | Out-File -Append -Encoding ascii "$Out\results.txt"
