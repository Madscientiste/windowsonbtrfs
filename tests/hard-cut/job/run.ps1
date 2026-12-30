# The programs of safe-write-cut write, and tell it over the serial port without anything in between: each line must
# reach the host right after its write. After the cut, it checks their files.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\SafeWrites.cs"
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()
$out = New-Object IO.StreamWriter $port.BaseStream
$out.AutoFlush = $true
$out.WriteLine()
[SafeWrites]::Out = $out
[SafeWrites]::Before = ''
[SafeWrites]::Folder = 'C:\lab\safe-write-cut'
if (Test-Path "$job\last.txt") {
    [SafeWrites]::Check(@(Get-Content "$job\safe.txt")) | ForEach-Object { $out.WriteLine($_) }
    $out.WriteLine('CHECK-DONE')
    $port.Close()
    return
}
New-Item -ItemType Directory -Force 'C:\lab\safe-write-cut' | Out-Null
[SafeWrites]::Make()
Start-Sleep 35 # the files have to be in a full save, or the driver can't use its log for them
[SafeWrites]::Write()
