# Start 1 (on SATA): makes Windows load its NVMe driver at startup, because the disk is an NVMe one from then on.
# Start 2 and 3: saves a numbered file every 200 ms, and says over the serial port which ones Windows called safe.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$round = (Get-Content "$job\round.txt").Trim()
if ($round -eq '0') {
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Services\stornvme'
    Set-ItemProperty $key Start 0
    Remove-Item -Recurse "$key\StartOverride" -ErrorAction SilentlyContinue
    return
}
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
$folder = "C:\lab\saved-$round"
New-Item -ItemType Directory -Force $folder | Out-Null
$data = New-Object byte[] 65536
$clock = [Diagnostics.Stopwatch]::StartNew()
$failed = 0
$seconds = if ($round -eq "1") { 40 } else { 600 } # the host cuts the power in round 2
$port.Write("`nWRITING`n")
for ($i = 0; $clock.Elapsed.TotalSeconds -lt $seconds; $i++) {
    for ($b = 0; $b -lt $data.Length; $b++) { $data[$b] = $i % 251 + 1 }
    try {
        $file = New-Object IO.FileStream "$folder\$i.bin", 'Create', 'Write', 'None', 4096, 'WriteThrough'
        try { $file.Write($data, 0, $data.Length); $file.Flush($true) } finally { $file.Close() }
        $port.Write("`nSAFE $i`n")
    } catch {
        $failed++
        $why = $_.Exception.InnerException.Message
        if ($why -ne $last) { $port.Write("`nFAILED $i after $([int]$clock.Elapsed.TotalSeconds) s: $why`n") }
        $last = $why
    }
    Start-Sleep -Milliseconds 200
}
$port.Write("`nEND failed=$failed`n")
Start-Sleep 5
