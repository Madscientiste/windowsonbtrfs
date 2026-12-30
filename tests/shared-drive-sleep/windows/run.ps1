# The Windows of test.sh: shares the drive with tools/share-drive.ps1, then writes files on it, with our driver.
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
function Drive {
    for ($i = 0; $i -lt 60; $i++) {
        $found = [IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'shared' }
        if ($found) { return $found.Name.TrimEnd('\') }
        Start-Sleep 1
    }
    throw 'no drive has the label shared'
}

Drive | Out-Null
& "$job\share-drive.ps1" -Label shared -Uuid (Get-Content "$job\uuid.txt")
$d = Drive
$step = Get-Content "$job\step.txt"
if ($step -ne 'write') {
    # Windows makes its own folders on a new drive a moment later.
    Start-Sleep 25
    if ($step -eq 'first') { return }
    $file = [IO.File]::Create("$d\other\keep")
    $file.Write([Text.Encoding]::ASCII.GetBytes("precious`n"), 0, 9)
    $file.Flush($true)
    $port.Write("`nWIN OTHER-WROTE one file, then lost power, as Windows on $((Get-Volume $d[0]).FileSystem)`n")
    Start-Sleep 60
}
$bytes = New-Object byte[] 104857600
[Random]::new(1).NextBytes($bytes)
[IO.File]::WriteAllBytes("$d\other\big", $bytes)
foreach ($i in 1..50) { [IO.File]::WriteAllText("$d\other\f$i", "$i`n") }
$sums = foreach ($file in Get-ChildItem "$d\other") {
    '{0}  other/{1}' -f (Get-FileHash $file.FullName).Hash.ToLower(), $file.Name
}
[IO.File]::WriteAllText("$d\other\sums", ($sums -join "`n") + "`n")
$port.Write("`nWIN OTHER-WROTE as Windows on $((Get-Volume $d[0]).FileSystem)`n")
