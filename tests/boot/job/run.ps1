# Runs in Windows booted from btrfs: proves which file system C: is on, and that it takes
# writes. The second boot checks that the file written in the first one survived.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$test = 'C:\lab\boot-test.bin'
if (-not (Test-Path "$job\hash.txt")) {
    # Not fsutil: WinBtrfs tells it NTFS on purpose, because some Windows programs refuse others.
    $format = [System.IO.DriveInfo]::new('C').DriveFormat
    "C: is $format" | Out-File "$Out\volumeinfo.txt"
    if ($format -ne 'Btrfs') { throw "C: is $format, not Btrfs" }
    # Without a real partition here, Windows can't tell its own boot partition from another system's.
    $boot = (Get-ItemProperty HKLM:\SYSTEM\Setup).SystemPartition
    if ($boot -notlike '\Device\HarddiskVolume*') { throw "the boot partition is $boot" }
    # Bit 2 is AVX. Windows only turns it on when the boot loader allows it.
    $cpu = Add-Type -PassThru -Name Cpu -Namespace Lab -MemberDefinition '[DllImport("kernel32.dll")] public static extern ulong GetEnabledXStateFeatures();'
    $states = $cpu::GetEnabledXStateFeatures()
    'processor states: 0x{0:x}' -f $states | Out-File "$Out\processor.txt"
    if (($states -band 4) -eq 0) { throw 'Windows does not use AVX' }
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
