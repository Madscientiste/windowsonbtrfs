# The normal user "bob". Each step is a script block, so run.ps1 can start one and wait for it.
param([string]$Step, [string]$At)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\btrfs.cs"

# A subvolume that looks like a snapshot of Windows. With a link in it, all in there is the real C:\Windows.
function Fake($Folder, $Name, [switch]$Link) {
    New-Item -ItemType Directory -Force $Folder | Out-Null
    [Btrfs]::Subvolume($Folder, $Name)
    if ($Link) {
        New-Item -ItemType Junction "$Folder\$Name\Windows" -Target C:\Windows | Out-Null
        return
    }
    New-Item -ItemType Directory "$Folder\$Name\Windows\System32" | Out-Null
    'x' | Set-Content "$Folder\$Name\Windows\System32\ntoskrnl.exe"
}

switch ($Step) {
    'link' { Fake $At 'Planted' -Link }
}
"$Step done"
