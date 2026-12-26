# Runs in Windows booted from btrfs: proves which file system C: is on, and that it takes
# writes. The second boot checks that the file written in the first one survived.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$test = 'C:\lab\boot-test.bin'
if (-not (Test-Path "$job\hash.txt")) {
    fsutil fsinfo volumeinfo C: | Out-File "$Out\volumeinfo.txt"
    Get-ComputerInfo -Property OsName, OsBuildNumber | Format-List | Out-File "$Out\os.txt"
    $buf = New-Object byte[] 50000000
    [System.Random]::new(1).NextBytes($buf)
    [System.IO.File]::WriteAllBytes($test, $buf)
    (Get-FileHash $test).Hash | Set-Content "$job\hash.txt"
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}
$same = (Get-FileHash $test).Hash -eq (Get-Content "$job\hash.txt")
"file intact after a reboot: $same" | Out-File "$Out\second-boot.txt"
if (-not $same) { throw 'the test file changed across the reboot' }
if (-not (Select-String -Path "$Out\volumeinfo.txt" -Pattern 'File System Name\s*:\s*Btrfs')) { throw 'C: is not btrfs' }
