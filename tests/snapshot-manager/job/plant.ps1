# A normal user runs this: a subvolume of their own, with a Windows in it.
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\btrfs.cs"
$name = '2099-01-01 00.00 Planted'
[Btrfs]::Subvolume($PSScriptRoot, $name)
New-Item -ItemType Directory "$PSScriptRoot\$name\Windows\System32" | Out-Null
'x' | Set-Content "$PSScriptRoot\$name\Windows\System32\ntoskrnl.exe"
