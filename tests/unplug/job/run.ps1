# Takes the Linux disk offline and back online, or tells the host on the serial port when to unplug it and when to
# plug it in. Writes what Windows shows after each step to results.txt.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$how = (Get-Content "$job\how.txt").Trim()
$disk = (Get-Partition | Where-Object { $_.Guid -like '{8e3d3a1c-*' } | Select-Object -First 1).DiskNumber
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
$lines = [Collections.Generic.List[string]]::new()
Add-Type -Namespace L -Name K -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern uint QueryDosDevice(string name, System.Text.StringBuilder target, uint size);
'@

function Find-Drive {
    @(Get-CimInstance Win32_Volume | Where-Object { $_.Label -eq 'linuxdata' -and $_.DriveLetter })
}
# Wait-Drive COUNT: waits up to 2 minutes until Windows shows COUNT drives for the Linux disk.
function Wait-Drive($count) {
    $start = Get-Date
    while (@(Find-Drive).Count -ne $count -and ((Get-Date) - $start).TotalSeconds -lt 120) { Start-Sleep 2 }
    $drives = @(Find-Drive)
    if ($drives.Count -ne $count) { "drives: $($drives.Count), not $count" } else { "drives: $count" }
}
function Step($name) {
    $port.Write("`nSTEP $name`n")
    if ($how -ne 'offline') { return }
    Set-Disk -Number $disk -IsOffline ($name -like 'unplug-*')
}
function Look($when) {
    $port.Write("`nLOOK $when`n")
    $lines.Add("$when, $(Wait-Drive 1)")
    $drive = @(Find-Drive)[0].DriveLetter
    if (-not $drive) { return }
    $target = New-Object Text.StringBuilder 300
    [void][L.K]::QueryDosDevice($drive, $target, 300)
    "$when, device: $target" | Out-File -Append "$Out\devices.txt"
    $lines.Add("$when, hostname: $(try { [IO.File]::ReadAllText("$drive\root\etc\hostname").Trim() } catch { 'unreadable' })")
    $lines.Add("$when, new file: $(try { [IO.File]::WriteAllText("$drive\home\shared\new.txt", 'x'); 'DONE' } catch { 'refused' })")
    $device = @(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains 'BtrfsDataVolume' })
    $lines.Add("$when, devices: $(($device.Status | Sort-Object) -join ' ')")
}

$lines.Add("at start, $(Wait-Drive 1)")
$d = @(Find-Drive)[0].DriveLetter
Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File "$Out\volumes.txt"
$parts = @(Get-Partition | Where-Object { $_.Guid -like '{8e3d3a1c-*' })
$lines.Add("at start, partitions: $($parts.Count), with a drive letter: $(@($parts | Where-Object { $_.DriveLetter -and $_.DriveLetter -ne [char]0 }).Count)")
$lines.Add("at start, devices: $((@(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains 'BtrfsDataVolume' }).Status | Sort-Object) -join ' ')")

# First round: a program maps a file, and closes it while the disk is away. Windows keeps the data in memory.
# It comes first, because then this is the last open file: on a drive that came back, Windows keeps others open.
if ($d) {
    $file = [IO.File]::Open("$d\home\shared\public.txt", 'Open', 'Read', 'Read')
    $map = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile($file, [NullString]::Value, 0, 'Read', $null, 'None', $true)
    $view = $map.CreateViewAccessor(0, 0, 'Read')
    [void]$view.ReadByte(0)
}
Step 'unplug-mapped'
$lines.Add("unplugged with a file mapped, $(Wait-Drive 0)")
# The map goes last: a file that is closed with its map gone leaves the memory at once.
if ($d) { $file.Close(); $view.Dispose(); $map.Dispose() }
Step 'plug-mapped'
Look 'back, closed while away'

# Second round: a file stays open while the disk is away, and while it comes back.
$d = @(Find-Drive)[0].DriveLetter
$file = if ($d) { [IO.File]::Open("$d\home\shared\public.txt", 'Open', 'Read', 'Read') }
Step 'unplug-open'
$lines.Add("unplugged with a file open, $(Wait-Drive 0)")
# Windows may still have the data in its cache, so this is not compared.
$buffer = New-Object byte[] 3
"read from the open file: $(try { [void]$file.Seek(0, 'Begin'); [void]$file.Read($buffer, 0, 3); [Text.Encoding]::ASCII.GetString($buffer) } catch { 'error' })" | Out-File -Append "$Out\devices.txt"
Step 'plug-open'
Look 'back, file still open'
if ($file) { $file.Close() }
$port.Write("`nCLOSED`n")
Start-Sleep 5
Look 'after the close'

# Third round: nothing is open.
Step 'unplug-closed'
$lines.Add("unplugged, $(Wait-Drive 0)")
Step 'plug-closed'
Look 'back again'
Get-PnpDevice | Where-Object { $_.InstanceId -like 'BTRFS\*' } | Format-Table Status, Present, InstanceId -AutoSize | Out-File -Width 200 "$Out\pnp.txt"
[IO.File]::WriteAllText("$Out\results.txt", (($lines -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))
$port.Close()
