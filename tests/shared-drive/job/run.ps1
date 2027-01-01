# See test.sh. First start: links a user to uid 1000, and lets the driver write to the shared drive with
# "wob-update share on". Second start: one turn as that user, then hibernation while a program writes.
# After waking up: one more turn. Every result goes to the serial port as a line that starts with WIN.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
function Say($line) { $port.Write("`nWIN $line`n") }
$phase = 'C:\lab\phase.txt'
function Share($to, $uuid) {
    $said = & "$job\wob-update.exe" share $to $uuid | ConvertFrom-Json
    if ($said.event -eq 'error') { throw $said.message }
    $said.drives | Where-Object uuid -eq $uuid | ForEach-Object { "$($_.label) $($_.letter) linux=$($_.linux) on=$($_.on)" }
}
# Busy TO WHAT: a program still uses the drive, so only the setting changes. The drive must stay open for everybody.
function Busy($to, $what) {
    try { Share $to $uuids[0] | Out-Null; Say "FAIL: $what, and ""$to"" said that it worked" }
    catch { Say "BUSY $what, $to`: $_" }
    $now = (& "$job\wob-update.exe" settings | ConvertFrom-Json).drives | Where-Object uuid -eq $uuids[0]
    $saved = (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\$($uuids[0])").Readonly
    try { Get-ChildItem "$d\" -ErrorAction Stop | Out-Null; Say "STILL OPEN $what, on=$($now.on), Readonly=$saved" }
    catch { Say "FAIL: $what, and then nobody could open the drive: $_" }
}
$password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
function Drive($label) {
    for ($i = 0; $i -lt 60; $i++) {
        $found = [IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq $label } | Select-Object -First 1
        if ($found) { return $found.Name.TrimEnd('\') }
        Start-Sleep 2
    }
    throw "no drive for $label"
}
function Turn($round) {
    Start-Process powershell.exe -Credential (New-Object PSCredential 'linked', $password) -WorkingDirectory C:\ -Wait `
        -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\as-user.ps1 $round $(Drive shared)"
    foreach ($line in Get-Content "C:\lab\results\round$round.txt") { Say $line }
}

if (-not (Test-Path $phase)) {
    New-LocalUser linked -Password $password | Out-Null
    Add-LocalGroupMember -SID S-1-5-32-545 -Member linked
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings'
    New-Item -Force $key | Out-Null
    New-ItemProperty $key (Get-LocalUser linked).SID.Value -Value 1000 -PropertyType DWord | Out-Null
    New-Item -ItemType Directory -Force C:\lab\results | Out-Null
    icacls C:\lab\results /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    Copy-Item "$job\as-user.ps1" C:\lab\
    Drive linuxsys | Out-Null
    $uuids = Get-Content "$job\uuids.txt"
    # Its small file was copied from another drive.
    try { Share on $uuids[1] | Out-Null; Say 'FAIL: a drive that Linux does not protect became writable' }
    catch { Say "REFUSED linuxsys: $_" }
    try { Share on $env:SystemDrive | Out-Null; Say 'FAIL: no drive at all was shared' }
    catch { Say "REFUSED no drive: $_" }
    Say "ENABLE $(Share on $uuids[0])"
    Say "OFF $(Share off $uuids[0])"
    try { 'x' | Set-Content "$(Drive shared)\off.txt"; Say 'FAIL: a write went through after "off"' }
    catch { Say "OFF write refused: $_" }
    $d = Drive shared
    $open = [IO.File]::OpenRead("$d\music\song.txt")
    Busy on 'an open file'
    $open.Close()
    Say "ENABLE $(Share on $uuids[0])"
    # Windows closes the file of a program once it runs. A file that is only mapped is closed too.
    Copy-Item C:\Windows\System32\cmd.exe "$d\lab.exe"
    $program = Start-Process "$d\lab.exe" '/k' -PassThru -WindowStyle Hidden -WorkingDirectory C:\
    Start-Sleep 2
    Busy off 'a running program'
    Stop-Process $program -Force
    $program.WaitForExit()
    Say "ENABLE $(Share on $uuids[0])"
    Remove-Item "$d\lab.exe"
    $open = [IO.File]::OpenRead("$d\music\song.txt")
    $map = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile($open, [NullString]::Value, 0, 'Read', $null, 'None', $true)
    $view = $map.CreateViewAccessor(0, 0, 'Read')
    $map.Dispose()
    $open.Close()
    Busy off 'a mapped file'
    $view.Dispose()
    Say "ENABLE $(Share on $uuids[0])"
    # Shared once, and then the Linux half went away. A drive that is gone can be turned off too.
    foreach ($uuid in $uuids[1], '01234567-89ab-cdef-0123-456789abcdef') {
        $key = "HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\$uuid"
        New-Item -Force $key | New-ItemProperty -Name Readonly -Value 0 -PropertyType DWord | Out-Null
        Share off $uuid | Out-Null
        Say "LOST $((Get-ItemProperty $key).Readonly)"
    }
    # Fast Startup would turn a normal shutdown into a hibernation too.
    reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
    powercfg /h on
    powercfg /h /type full
    '1' | Set-Content $phase
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}

if ((Get-Content $phase) -eq '2') {
    Say 'FRESH: Windows started again instead of waking up'
    '3' | Set-Content $phase
    return
}
if ((Get-Content $phase) -eq '3') { return }

Turn 1
$d = Drive shared
'2' | Set-Content $phase
Write-VolumeCache C
# Written without a flush, a moment before sleep.
New-Item -ItemType Directory "$d\sleep" | Out-Null
[IO.File]::WriteAllText("$d\sleep\before.txt", 'written just before sleep')
# A program that saves all the time, so that some of its writes wait at the gate during sleep.
New-Item -ItemType Directory "$d\churn" | Out-Null
$churn = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', @"
`$b = New-Object byte[] 1048576
for (`$i = 0; ; `$i++) { `$f = [IO.File]::Open('$d\churn\' + (`$i % 64) + '.bin', 'Create'); `$f.Write(`$b, 0, `$b.Length); `$f.Flush(`$true); `$f.Close() }
"@
$open = [IO.File]::Open("$d\music\noise.bin", 'Open', 'Read', 'ReadWrite, Delete')
$buf = New-Object byte[] 65536
$open.Read($buf, 0, $buf.Length) | Out-Null
Start-Sleep 5
Say 'READY'
$before = Get-Date
shutdown /h
while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
Say 'RESUMED'
'3' | Set-Content $phase
Stop-Process -Id $churn.Id -Force -ErrorAction SilentlyContinue
Say "file open during sleep: $(try { $open.Position = 40000000; $open.Read($buf, 0, $buf.Length) | Out-Null; 'still read' } catch { 'refused' })"
Turn 2
