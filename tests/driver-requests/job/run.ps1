# Runs as the lab administrator: makes one normal user, then runs each step of as-user.ps1 as that user.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function Say($text) {
    $port = New-Object System.IO.Ports.SerialPort COM1, 115200
    $port.Open(); $port.Write("`n$text`n"); $port.Close()
}
$password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
New-LocalUser stranger -Password $password | Out-Null
Add-LocalGroupMember -SID S-1-5-32-545 -Member stranger
New-Item -ItemType Directory -Force C:\lab\results | Out-Null
icacls C:\lab\results /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
Copy-Item "$job\as-user.ps1" C:\lab\as-user.ps1
function Step($step) {
    Start-Process powershell.exe -Credential (New-Object PSCredential 'stranger', $password) -WorkingDirectory C:\ -Wait `
        -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\as-user.ps1 $step"
}
# The steps that only answer come first. The last ones crashed Windows before the fixes, so they go one by one.
Step safe
# Developer Mode lets anybody make a symbolic link, as on NTFS.
$key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
New-Item -Force $key | Out-Null
New-ItemProperty -Force $key AllowDevelopmentWithoutDevLicense -Value 1 -PropertyType DWord | Out-Null
Step developer
foreach ($step in 'control', 'volume', 'ranges', 'retrieval') { Step $step }
Say 'WINDOWS still runs'
