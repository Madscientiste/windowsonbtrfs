# Runs ListWhileDeleting.cs as a normal user. Its lines go to the disk of the results, which works when C: is frozen.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
New-LocalUser stranger -Password $password | Out-Null
Add-LocalGroupMember -SID S-1-5-32-545 -Member stranger
# Developer Mode lets a normal user make symbolic links.
reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v AllowDevelopmentWithoutDevLicense /t REG_DWORD /d 1 /f | Out-Null
New-Item -ItemType Directory -Force C:\lab\busy | Out-Null
icacls C:\lab\busy /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
Copy-Item "$job\ListWhileDeleting.cs" C:\lab\ListWhileDeleting.cs
$code = "Add-Type -Path C:\lab\ListWhileDeleting.cs; [ListWhileDeleting]::Run('C:\lab\busy', '$Out\results.txt', 60)"
Start-Process powershell.exe -Credential (New-Object PSCredential 'stranger', $password) -WorkingDirectory C:\ -Wait `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
if (-not (Select-String -Quiet '^PASS' "$Out\results.txt")) { throw 'the test did not pass' }
