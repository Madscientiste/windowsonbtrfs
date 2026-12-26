# Installs WinBtrfs. The disk is converted to btrfs after the shutdown, so the driver must
# already be in Windows by then.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Start-Process rundll32.exe -ArgumentList "setupapi.dll,InstallHinfSection DefaultInstall 132 $job\winbtrfs\btrfs.inf" -Wait
Get-Service btrfs | Format-List | Out-File "$Out\service.txt"
if (-not (Test-Path C:\Windows\System32\drivers\btrfs.sys)) { throw 'btrfs.sys is not in the drivers folder' }
