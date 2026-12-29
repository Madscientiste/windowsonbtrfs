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
function Writable($when) {
    try {
        Write-VolumeCache C
        [IO.File]::WriteAllText("C:\lab\probe-$when.txt", 'x')
        Say "WINDOWS disk after $when writable"
    } catch { Say "WINDOWS disk after $when NOT writable: $($_.Exception.Message)" }
}
# The steps that only answer come first. The last ones crashed Windows before the fixes, so they go one by one.
Step safe
# For the second review: a private Linux folder, a sticky one, and a file of uid 0 that keeps its Windows permissions.
New-Item -ItemType Directory -Force C:\lab\home, C:\lab\tmp | Out-Null
Set-Content C:\lab\home\notes.txt 'private notes'
Set-Content C:\lab\tmp\other.txt 'anybody may write'
Set-Content C:\lab\results\root-owned.txt 'root'
& C:\lab\as-user.ps1 admin
Step review2
# For the third review: files that a user may only read, and ada, whose Linux user 1000 has a file anybody may write.
New-Item -ItemType Directory -Force C:\lab\ow | Out-Null
foreach ($n in 'readable1', 'readable2', 'readable3', 'readable4') {
    $f = "C:\lab\ow\$n.txt"
    Set-Content $f "text of $n"
    $acl = New-Object Security.AccessControl.FileSecurity
    $acl.SetAccessRuleProtection($true, $false)
    foreach ($sid in 'S-1-5-32-544', 'S-1-5-18') { $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier $sid), 'FullControl', 'Allow'))) }
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier 'S-1-5-32-545'), 'ReadAndExecute', 'Allow')))
    [IO.File]::SetAccessControl($f, $acl)
}
Set-Content C:\lab\ow\readable4.txt -Stream s 'text of the stream'
New-LocalUser ada -Password $password | Out-Null
Add-LocalGroupMember -SID S-1-5-32-545 -Member ada
$mappings = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings'
New-Item -Path $mappings -Force | Out-Null
New-ItemProperty -Path $mappings -Name (Get-LocalUser ada).SID.Value -Value 1000 -PropertyType DWord -Force | Out-Null
Start-Sleep -Seconds 5
New-Item -ItemType Directory -Force C:\lab\home2 | Out-Null
Set-Content C:\lab\home2\shared.txt 'shared by ada'
& C:\lab\as-user.ps1 admin3
Step review3
$sizes = Get-ChildItem C:\lab\ow | ForEach-Object { "$($_.Name) $($_.Length)" }
Say "WINDOWS review3 sizes $($sizes -join ', '), stream $((Get-Item C:\lab\ow\readable4.txt -Stream s).Length)"
Step mknod
Start-Sleep -Seconds 40
Writable 'mknod'
# For the fourth review, without Developer Mode. Each of these set C: read-only before its fix, so a check follows each.
& C:\lab\as-user.ps1 admin4
foreach ($step in 'subvol', 'reparse', 'ea', 'sd', 'stream-make', 'stream', 'legacy', 'races') {
    Step "review4-$step"
    Writable $step
}
# Developer Mode lets anybody make a symbolic link, as on NTFS.
$key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
New-Item -Force $key | Out-Null
New-ItemProperty -Force $key AllowDevelopmentWithoutDevLicense -Value 1 -PropertyType DWord | Out-Null
Step developer
foreach ($step in 'control', 'volume', 'ranges', 'retrieval', 'zero', 'csum') { Step $step }
Writable 'all'
# This one stopped Windows before the fix, so it comes last.
Step usage
Say 'WINDOWS still runs'
