# Windows keeps the content of a closed file in memory, so that the next program reads it from there. It must never show
# content that the file no longer has.
Add-Type -Path "$PSScriptRoot\Kept.cs"
function Read-Bytes { [long](Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter "Name='_Total'").DiskReadBytesPersec }

function Change {
    $size = 200MB
    [Kept]::Make("$Dir\big.bin", $size / 1MB)
    Write-VolumeCache C
    $before = Read-Bytes
    if ([Kept]::Length("$Dir\big.bin") -ne $size) { Fail 'the file is not whole'; return }
    $read = (Read-Bytes) - $before
    $text = "$([int]($read / 1MB)) MB came from the disk to read a closed file of $($size / 1MB) MB again"
    # Windows itself reads a little at the same time.
    if ($read -lt $size / 4) { Pass $text } else { Fail $text }

    $cases = 'replaced', 'emptied', 'shorter, then longer', 'deleted and made again', 'written past the cache', 'replaced stream'
    if ((Get-Volume C).FileSystem -ne 'NTFS') { $cases += "made of another file's blocks" }
    foreach ($case in $cases) {
        $wrong = [Kept]::Case("$Dir\$($cases.IndexOf($case)).bin", $case)
        if ($wrong) { Fail "a file that was ${case}: $wrong" } else { Pass "a file that was $case shows only its new content" }
    }
}
