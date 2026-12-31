# Puts WoB Manager and the snapshot program on C:, with a line in the Start menu, and turns the daily snapshots on.
# Run it as administrator, from the folder that build-all.sh made. Again is fine: then it brings the new programs, and
# leaves your settings. The USB stick puts that folder in its place itself, and Windows runs this at the first sign-in.
#Requires -RunAsAdministrator
$ErrorActionPreference = 'Stop'
$folder = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Windows on btrfs'
$link = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'WoB Manager.lnk'

if ($PSScriptRoot -ne $folder) {
    New-Item -ItemType Directory -Force $folder | Out-Null
    # It stops here when WoB Manager is open: close it first.
    Copy-Item "$PSScriptRoot\*" $folder -Recurse -Force
}
if (!(Test-Path $link)) {
    & "$folder\wob-snapshot.exe" settings --daily on
    if ($LASTEXITCODE) { throw 'the daily snapshots are not on' }
    # The last step, so that a run that stopped halfway starts over.
    $made = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    $made.TargetPath = "$folder\wob-manager.exe"
    $made.Description = 'Snapshots and settings of Windows on btrfs'
    $made.Save()
}
