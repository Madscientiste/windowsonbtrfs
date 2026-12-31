# The EICAR test file is a harmless text that every virus scanner reports. Defender must find it on C:, and programs that
# change a file during a scan must see no error.
# Run it on the NTFS VM too: both must pass.
# LATE=1 wants a driver that never waits for a scan (DEFINE=SCAN_TRIES=0 system/driver/build.sh). It must drop the content
# of a cancelled transaction when the scan ends.
# In two parts, so this script is not the test file itself.
$virus = [Text.Encoding]::ASCII.GetBytes('X5O!P%@AP[4\PZX54(P^)7CC)7}$' + 'EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*')
$clean = [Text.Encoding]::ASCII.GetBytes('x' * $virus.Length)

function Change {
    # Defender only starts to watch some time after the desktop.
    $end = (Get-Date).AddMinutes(5)
    while (-not (Get-MpComputerStatus).RealTimeProtectionEnabled) {
        if ((Get-Date) -gt $end) { throw 'Defender is off' }
        Start-Sleep 5
    }
    Start-Sleep 60
    $service = Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs -ErrorAction SilentlyContinue
    Note "name of the driver object: $($service.ObjectName)"

    $ways = [ordered]@{
        new    = { [IO.File]::WriteAllBytes("$Dir\new.com", $virus) }
        write  = { $f = [IO.File]::Open("$Dir\write.com", 'Open', 'Write'); $f.Write($virus, 0, $virus.Length); $f.Close() }
        mapped = {
            $m = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile("$Dir\mapped.com", 'Open', [NullString]::Value, $virus.Length)
            $v = $m.CreateViewAccessor(0, $virus.Length); $v.WriteArray(0, $virus, 0, $virus.Length); $v.Flush(); $v.Dispose(); $m.Dispose()
        }
    }
    foreach ($name in 'write', 'mapped') {
        [IO.File]::WriteAllBytes("$Dir\$name.com", $clean)
        foreach ($i in 1..3) { [void][IO.File]::ReadAllBytes("$Dir\$name.com"); Start-Sleep -Milliseconds 300 }
    }
    foreach ($way in $ways.Keys) {
        Must "Defender finds a virus that arrives by: $way" {
            try { & $ways[$way] } catch { if ("$_" -notmatch 'virus') { throw } }
            $path = "$Dir\$way.com"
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

    Add-Type -Path "$PSScriptRoot\Busy.cs"
    if (Test-Path "$PSScriptRoot\late.txt") {
        $errors = [Busy]::Cancel($Dir, 20, $true)
        Must 'after a cancel that did not wait, the old content is back once the scans end' { if ($errors) { throw $errors } }
        return
    }
    $errors = [Busy]::Run($Dir, 40)
    Note "$([Busy]::Opens) scans were asked for during $([Busy]::Changes) changes"
    Must 'programs change a file during its scan' { if ($errors) { throw $errors } }
    $errors = [Busy]::Cancel($Dir, 100, $false)
    Must 'a cancelled transaction brings the old content back during a scan' { if ($errors) { throw $errors } }
}
