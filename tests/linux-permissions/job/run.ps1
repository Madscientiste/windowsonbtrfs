# First start: makes two normal Windows users, and links one of them to number 1000 of Linux.
# Next start: each of them tries the files that Linux made in the meantime.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
$users = 'stranger', 'linked' # the stranger first, when no file has been opened yet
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
    function Try-As($user, $name) {
        Start-Process powershell.exe -Credential (New-Object PSCredential $user, $password) -WorkingDirectory C:\ -Wait `
            -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\as-user.ps1 $name"
        foreach ($line in Get-Content "C:\lab\results\$name.txt") { $port.Write("`nWINDOWS $line`n") }
    }
    foreach ($u in $users) { Try-As $u $u }
    # Windows writes a new list to everything in a folder when somebody changes the folder's permissions.
    icacls C:\lab\linux /grant '*S-1-5-32-544:(OI)(CI)F' | Out-Null
    if ($LASTEXITCODE) { throw 'icacls failed' }
    Try-As stranger stranger-later
    # An administrator is like root: the mode does not count.
    $port.Write("`nWINDOWS admin private.txt $([IO.File]::ReadAllText('C:\lab\linux\private.txt').Trim())`n")
    $port.Write("`nCHECKED`n")
}
$port.Close()
