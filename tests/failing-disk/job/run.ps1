# Start 1 (on SATA): makes Windows load its NVMe driver at startup, because the disk is an NVMe one from then on.
# The other starts: saves numbered files, and says over the serial port which ones Windows called safe.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$round = (Get-Content "$job\round.txt").Trim()
$second = "HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\$((Get-Content "$job\uuid.txt").Trim())"
if ($round -eq '0') {
    # The driver only reads a second disk, unless it finds this value.
    New-Item -Force $second | Out-Null
    Set-ItemProperty $second Readonly 0 -Type DWord
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Services\stornvme'
    Set-ItemProperty $key Start 0
    Remove-Item -Recurse "$key\StartOverride" -ErrorAction SilentlyContinue
    return
}
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
if ($round -eq 'data') { & "$job\data.ps1" $second $port; return }
$folder = "C:\lab\saved-$round"
New-Item -ItemType Directory -Force $folder | Out-Null
$data = New-Object byte[] 65536
# Round 4 is about a short save in the log. It only takes files that a full save has seen. The pauses are short, so that
# the refused flush meets one of these saves, and not one of Windows itself.
$mode = 'Create'
$pause = 200
$count = 3000
if ($round -eq '4') {
    $mode = 'Open'
    $pause = 10
    $count = 1000
    foreach ($i in 0..($count - 1)) { [IO.File]::WriteAllBytes("$folder\$i.bin", $data) }
}
$open = New-Object IO.FileStream "$folder\open.bin", 'Create', 'Write', 'ReadWrite'
$open.Flush($true)
# This handle has nothing of its own to write, so its question always reaches the driver.
$ask = New-Object IO.FileStream "$folder\open.bin", 'Open', 'Write', 'ReadWrite'
$clock = [Diagnostics.Stopwatch]::StartNew()
$failed = 0
$seconds = if ($round -eq "1") { 40 } else { 600 } # the host cuts the power in the later rounds
$port.Write("`nWRITING`n")
for ($i = 0; $i -lt $count -and $clock.Elapsed.TotalSeconds -lt $seconds; $i++) {
    for ($b = 0; $b -lt $data.Length; $b++) { $data[$b] = $i % 251 + 1 }
    try {
        $open.WriteByte(1)
        $open.Flush()
        $file = New-Object IO.FileStream "$folder\$i.bin", $mode, 'Write', 'None', 4096, 'WriteThrough'
        try { $file.Write($data, 0, $data.Length); $file.Flush($true) } finally { $file.Close() }
        $port.Write("`nSAFE $i`n")
    } catch {
        $failed++
        $why = $_.Exception.InnerException.Message
        if ($why -ne $last) { $port.Write("`nFAILED $i after $([int]$clock.Elapsed.TotalSeconds) s: $why`n") }
        $last = $why
        if ($failed -eq 1) {
            # Changes were lost, so each later question must get a no too.
            foreach ($n in 1..3) {
                $answer = try { $ask.Flush($true); 'yes' } catch { 'no' }
                $port.Write("`nASKED $answer`n")
                Start-Sleep 1
            }
        }
    }
    Start-Sleep -Milliseconds $pause
}
$port.Write("`nEND failed=$failed`n")
Start-Sleep 5
