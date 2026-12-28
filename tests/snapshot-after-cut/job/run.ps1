# First start: takes a snapshot, then overwrites files safely until the VM is stopped.
# Second start, from the snapshot: only says which state this Windows is in.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()
function Say($text) { $port.Write("`n$text`n") }
if (Test-Path "$job\started.txt") {
    Say "STATE $(Get-Content C:\lab\state.txt)"
    $port.Close()
    return
}
'x' | Set-Content "$job\started.txt"
'before' | Set-Content C:\lab\state.txt
New-Item -ItemType Directory C:\lab\safe | Out-Null
$files = foreach ($i in 0..19) {
    [IO.File]::WriteAllBytes("C:\lab\safe\$i", [Text.Encoding]::ASCII.GetBytes('00000000' * 512))
    New-Object IO.FileStream "C:\lab\safe\$i", 'Open', 'Write', 'ReadWrite'
}
& "$job\snapshot.exe" 'Good' | Out-Null
if ($LASTEXITCODE) { throw 'no snapshot' }
'after' | Set-Content C:\lab\state.txt
Start-Sleep 35 # the files have to be in a full save, or the driver can't use its log for them
for ($n = 1; ; $n++) {
    $file = $files[$n % 20]
    $file.Position = 0
    $file.Write([Text.Encoding]::ASCII.GetBytes($n.ToString('00000000') * 512), 0, 4096)
    $file.Flush($true)
    Say "ACK $($n % 20) $n"
}
