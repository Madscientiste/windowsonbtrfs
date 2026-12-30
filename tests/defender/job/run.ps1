# The EICAR test file is a harmless text that every virus scanner reports. Defender must find it on C:, and programs that
# change a file during a scan must see no error.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
function Say($text) { $port.Write("`n$text`n") }
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; Say "DEFENDER PASS  $name" }
    catch { Say "DEFENDER FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" }
}
# In two parts, so this script is not the test file itself.
$virus = [Text.Encoding]::ASCII.GetBytes('X5O!P%@AP[4\PZX54(P^)7CC)7}$' + 'EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*')
$clean = [Text.Encoding]::ASCII.GetBytes('x' * $virus.Length)
$dir = 'C:\lab\defender'
New-Item -ItemType Directory -Force $dir | Out-Null

# Defender only starts to watch some time after the desktop.
$end = (Get-Date).AddMinutes(5)
while (-not (Get-MpComputerStatus).RealTimeProtectionEnabled) {
    if ((Get-Date) -gt $end) { throw 'Defender is off' }
    Start-Sleep 5
}
Start-Sleep 60
$service = Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs -ErrorAction SilentlyContinue
Say "DEFENDER NOTE  name of the driver object: $($service.ObjectName)"

$ways = [ordered]@{
    new    = { [IO.File]::WriteAllBytes("$dir\new.com", $virus) }
    write  = { $f = [IO.File]::Open("$dir\write.com", 'Open', 'Write'); $f.Write($virus, 0, $virus.Length); $f.Close() }
    mapped = {
        $m = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile("$dir\mapped.com", 'Open', [NullString]::Value, $virus.Length)
        $v = $m.CreateViewAccessor(0, $virus.Length); $v.WriteArray(0, $virus, 0, $virus.Length); $v.Flush(); $v.Dispose(); $m.Dispose()
    }
}
foreach ($name in 'write', 'mapped') {
    [IO.File]::WriteAllBytes("$dir\$name.com", $clean)
    foreach ($i in 1..3) { [void][IO.File]::ReadAllBytes("$dir\$name.com"); Start-Sleep -Milliseconds 300 }
}
foreach ($way in $ways.Keys) {
    Check "Defender finds a virus that arrives by: $way" {
        try { & $ways[$way] } catch { if ("$_" -notmatch 'virus') { throw } }
        $path = "$dir\$way.com"
        $end = (Get-Date).AddSeconds(40)
        while ($true) {
            try { [void][IO.File]::ReadAllBytes($path); $seen = 'the file can be read' }
            catch { $seen = "$($_.Exception.InnerException.Message)"; if ($seen -match 'virus') { break } }
            if ("$((Get-MpThreatDetection).Resources)" -match [regex]::Escape($path)) { break }
            if ((Get-Date) -gt $end) { throw $seen }
            Start-Sleep 2
        }
    }
}

Add-Type -Path "$job\Busy.cs"
if (Test-Path "$job\late.txt") {
    $errors = [Busy]::Cancel($dir, 20, $true)
    Check 'after a cancel that did not wait, the old content is back once the scans end' { if ($errors) { throw $errors } }
    Say 'DEFENDER done'
    return
}
$errors = [Busy]::Run($dir, 40)
Say "DEFENDER NOTE  $([Busy]::Opens) scans were asked for during $([Busy]::Changes) changes"
Check 'programs change a file during its scan' { if ($errors) { throw $errors } }
$errors = [Busy]::Cancel($dir, 100, $false)
Check 'a cancelled transaction brings the old content back during a scan' { if ($errors) { throw $errors } }
Say 'DEFENDER done'
