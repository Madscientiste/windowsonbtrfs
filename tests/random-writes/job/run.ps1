# Changes files at random, and compares them with a copy in memory. Then again after a reboot.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$d = 'C:\lab\random'
if (Test-Path "$job\second.txt") {
    foreach ($line in Get-Content "$job\second.txt") {
        $name, $hash = $line -split ' '
        $now = (Get-FileHash "$d\$name").Hash
        "$(if ($now -eq $hash) { 'PASS' } else { 'FAIL' }) $name after a reboot" | Out-File -Append -Encoding ascii "$Out\results.txt"
    }
    return
}
$seconds = if (Test-Path "$job\seconds.txt") { [int](Get-Content "$job\seconds.txt") } else { 40 }
New-Item -ItemType Directory -Force $d | Out-Null
Add-Type -Path "$job\RandomWrites.cs"
$seed = if (Test-Path "$job\seed.txt") { [int](Get-Content "$job\seed.txt") } else { Get-Random }
"seed $seed" | Out-File -Encoding ascii "$Out\results.txt"
[RandomWrites]::Run($d, $seed, $seconds) | Out-File -Append -Encoding ascii "$Out\results.txt"
Get-ChildItem $d -File | ForEach-Object { "$($_.Name) $((Get-FileHash $_.FullName).Hash)" } | Out-File -Encoding ascii "$job\second.txt"
New-Item "$job\reboot" | Out-Null
