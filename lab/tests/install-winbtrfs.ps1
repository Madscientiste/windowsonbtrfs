# Installs the WinBtrfs driver that sits next to this script, without any prompt.
param([string]$Out)
$ErrorActionPreference = 'Stop'
# Windows asks before it installs a driver from a publisher it doesn't know yet.
$cert = (Get-AuthenticodeSignature "$PSScriptRoot\btrfs.cat").SignerCertificate
$store = [System.Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher', 'LocalMachine')
$store.Open('ReadWrite')
$store.Add($cert)
$store.Close()
Start-Process rundll32.exe -ArgumentList "setupapi.dll,InstallHinfSection DefaultInstall 132 $PSScriptRoot\btrfs.inf" -Wait
Get-Service btrfs | Format-List | Out-File "$Out\install.txt"
if (-not (Test-Path C:\Windows\System32\drivers\btrfs.sys)) { throw 'btrfs.sys is not in the drivers folder' }
