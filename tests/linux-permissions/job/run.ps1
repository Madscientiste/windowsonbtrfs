# First start: makes two normal Windows users, and links one of them to number 1000 of Linux.
# Next start: each of them tries the files that Linux made in the meantime.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
$users = 'linked', 'stranger'
$password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
if (-not (Test-Path "$job\check.txt")) {
    foreach ($u in $users) {
        New-LocalUser $u -Password $password | Out-Null
        Add-LocalGroupMember -SID S-1-5-32-545 -Member $u
    }
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings'
    New-Item -Force $key | Out-Null
    New-ItemProperty $key (Get-LocalUser linked).SID.Value -Value 1000 -PropertyType DWord | Out-Null
    New-Item -ItemType Directory -Force C:\lab\results | Out-Null
    icacls C:\lab\results /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    $port.Write("`nREADY`n")
} else {
    Copy-Item "$job\as-user.ps1" C:\lab\as-user.ps1
    foreach ($u in $users) {
        Start-Process powershell.exe -Credential (New-Object PSCredential $u, $password) -WorkingDirectory C:\ -Wait `
            -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\as-user.ps1 $u"
        foreach ($line in Get-Content "C:\lab\results\$u.txt") { $port.Write("`nWINDOWS $line`n") }
    }
    # An administrator is like root: the mode does not count.
    $port.Write("`nWINDOWS admin private.txt $([IO.File]::ReadAllText('C:\lab\linux\private.txt').Trim())`n")
    $port.Write("`nCHECKED`n")
}
$port.Close()
