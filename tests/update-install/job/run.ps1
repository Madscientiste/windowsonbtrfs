param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
. "$job\window.ps1"
$snapshot = $tool
$tool = "$folder\wob-update.exe"
$drivers = 'C:\Windows\System32\drivers'
$service = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs'
$waits = 'HKLM:\SOFTWARE\btrfs-driver-update'
function Next-Driver { Split-Path -Leaf (Get-ItemProperty $service).ImagePath }
function Snapshots { @((& $snapshot --json list | ConvertFrom-Json).snapshots | Where-Object label -EQ 'Before the update') }
# btrfs lists the files in the order in which they came.
function Sum($files) { (Get-ChildItem $files -ErrorAction SilentlyContinue | Sort-Object Name | Get-FileHash).Hash -join ' ' }
function Has-Name { (Get-ItemProperty $service).ObjectName -eq '\FileSystem\CsvFs' }
# All that an update changes, as one text.
function State {
    $wait = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager').PendingFileRenameOperations
    "$(Next-Driver) $(Has-Name) $((Get-ChildItem "$drivers\btrfs*").Name) $(Sum "$folder\*.exe") $(Snapshots | ForEach-Object id) $wait"
}
function Refused($what, $version, $why) {
    $before = State
    $said = Tool install $version
    Check "$what is refused, and changes nothing" ($said.event -eq 'error' -and $said.message -match $why -and (State) -eq $before)
}
function Start-Server {
    Remove-Item "$job\ready.txt" -ErrorAction SilentlyContinue
    Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File $job\server.ps1" -WindowStyle Hidden
    foreach ($i in 1..60) { if (!(Test-Path "$job\ready.txt")) { Start-Sleep 1 } }
}
$starts = 'first', 'second', 'third', 'fourth', 'fifth'
$start = $starts | Where-Object { !(Test-Path "$job\$_.txt") } | Select-Object -First 1
'x' | Set-Content "$job\$start.txt"

function First {
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item "$job\old\*.exe" $folder
    Copy-Item "$drivers\$(Next-Driver)" "$Out\btrfs.sys"
    # As in an install from before the driver had this name.
    Remove-ItemProperty $service ObjectName
    Check 'it says which driver runs' ((Tool settings).driver -eq (Next-Driver))
}

function Second {
    Start-Server
    $old = Next-Driver
    New-Item -ItemType Directory "$folder\new" | Out-Null
    'half' | Set-Content "$folder\new\btrfs.sys"
    Check 'it finds six' (@((Tool check).new).Count -eq 6)
    Check 'the check clears what a stopped update left' (!(Test-Path "$folder\new"))
    Check 'a driver from before the update gets no name' (!(Has-Name))

    Refused 'a version that is not on the list' '0.9.0' 'not on the list'
    Refused 'a changed driver' '0.2.1' 'btrfs\.sys is not'
    Refused 'a program that was cut' '0.2.2' 'wob-manager\.exe is not'
    Refused 'a driver with a damaged signature' '0.2.4' 'signature of the new driver is damaged'
    # tools/driver-update/update.ps1 leaves this key until the restart.
    New-Item $waits | Out-Null
    Refused 'an update while a driver waits for a restart' '0.2.0' 'Restart first'
    Remove-Item $waits
    if ((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State -ErrorAction SilentlyContinue).UEFISecureBootEnabled) {
        Refused 'with Secure Boot, a driver of someone else' '0.2.3' 'Secure Boot is on'
    } else { Say 'not checked: Secure Boot is off' }
    $held = [IO.File]::Open('C:\Windows\wob-snapshots.lock', 'OpenOrCreate', 'Read', 'None')
    Refused 'an update without its snapshot' '0.2.0' 'the snapshot failed, so nothing changed'
    $held.Close()
    # A file that only has a size takes no room on btrfs. This one asks for the room itself.
    Add-Type -Name File -Namespace Room -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool SetFileInformationByHandle(Microsoft.Win32.SafeHandles.SafeFileHandle file, int kind, ref long size, int length);'
    $room = [long]((Get-PSDrive C).Free - 4GB)
    $full = [IO.File]::Create('C:\lab\full.bin')
    [Room.File]::SetFileInformationByHandle($full.SafeFileHandle, 5, [ref]$room, 8) | Out-Null
    $full.Close()
    Write-VolumeCache C
    Refused 'an update on a full disk' '0.2.0' 'GB free'
    Remove-Item C:\lab\full.bin

    Copy-Item "$drivers\$old" "$drivers\btrfs-0.0.9.sys"
    # The newest one is the only one with a button.
    '0.2.0' | Set-Content "$job\list.txt"
    Tool check --now | Out-Null
    '0.2.0', '0.3.0' | Set-Content "$job\list.txt"
    Open-Window
    Click 'Updates'
    Wait-For 'Version 0.2.0 is available' | Out-Null
    Shot 'found'
    Click 'Install'
    Check 'the window asks first' ((Focus) -eq 'Cancel' -and (Next-Driver) -eq $old)
    Shot 'question'
    Press '+{TAB}{ENTER}'
    Wait-For 'Version 0.2.0 is installed' 120 | Out-Null
    Wait-For 'Restart the PC to finish the update' | Out-Null
    Shot 'installed'
    Stop-Process $program
    Check 'its snapshot is there' (@(Snapshots).Count -eq 1)
    Check 'the next start takes the new driver, and the old one stays' ((Next-Driver) -eq 'btrfs-0.2.0.sys' -and (Test-Path "$drivers\$old"))
    Check 'the new driver gets the name that packaged apps need' (Has-Name)
    $note = Get-Content "$drivers\btrfs-update.sha256"
    $sums = $old, 'btrfs-0.2.0.sys' | ForEach-Object { "$((Get-FileHash "$drivers\$_").Hash.ToLower())  $_" }
    $previous = (Get-ItemProperty $service).PreviousImagePath
    Check 'the way back by hand gives the driver that runs now' (!(Compare-Object $note $sums -SyncWindow 0) -and $previous -eq "system32\drivers\$old" -and (Test-Path $waits))
    Check 'an older one is gone' (!(Test-Path "$drivers\btrfs-0.0.9.sys"))
    $now = Tool check
    Check 'it waits for a restart' ($now.restart -and $now.driver -eq $old -and $now.version -eq '0.1.0')
    Refused 'a second one before the restart' '0.2.0' 'Restart first'
}

function Third {
    Start-Server
    $now = Tool check --now
    Check 'the new driver runs' ($now.driver -eq 'btrfs-0.2.0.sys' -and !$now.restart)
    Check 'the new programs too' ($now.version -eq '0.2.0' -and (Sum "$folder\*.exe") -eq (Sum "$job\releases\v0.2.0\*.exe"))
    Check 'nothing is left of the download' (!(Test-Path "$folder\new"))
    Check 'the same version is not offered again' ($now.new.version -notcontains '0.2.0')
    # As after an update by a version that did not know the name.
    Remove-ItemProperty $service ObjectName
    Check 'the next check adds the missing name, and asks for a restart' ((Tool check).restart -and (Has-Name))
    Remove-Item $waits
    Check 'it asks only once' (!(Tool check).restart)
    Check 'the one with a driver that can not start is installed' ((Tool install '0.3.0').event -eq 'installed')
}

function Fourth {
    $now = Tool settings
    Check 'the driver from before the update runs again' ($now.driver -eq 'btrfs-0.2.0.sys' -and $now.version -eq '0.2.0')
    Check 'this Windows can be kept' ((& $snapshot --json keep | ConvertFrom-Json).event -eq 'kept')
}

# Microsoft's loader counts the number of a deleted partition, and Windows doesn't. So Windows names a wrong boot partition.
function Fifth {
    Start-Server
    $named = (Get-ItemProperty HKLM:\SYSTEM\Setup).SystemPartition
    if ([IO.File]::Exists("\\?\GLOBALROOT$named\EFI\WindowsOnBtrfs\loader.efi")) { Say "not checked: Windows names the right boot partition, $named" }
    # The first one is of the Linux on this disk.
    Get-Partition | Where-Object GptType -EQ '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}' | Sort-Object Offset |
        Select-Object -Last 1 | Add-PartitionAccessPath -AccessPath S:
    $boot = 'S:\EFI\WindowsOnBtrfs'
    if (Test-Path "$job\db.pem") { Tool import-key $job | Out-Null }
    '0.4.0' | Set-Content "$job\list.txt"
    Tool check --now | Out-Null
    $before = Sum "$boot\loader.efi"
    $said = Tool install '0.4.0'
    $note = Get-Content "$boot\installed.txt" -ErrorAction SilentlyContinue
    Check "the new boot loader is on our boot partition: $($said.event) $($said.message)" ((Sum "$boot\loader.efi") -ne $before -and
        (Sum "$boot\loader-old.efi") -eq $before -and $note -contains "$((Sum "$job\releases\v0.4.0\loader.efi").ToLower())  loader.efi")
}

try { & $start } catch { Check "$_ $($_.ScriptStackTrace)" $false }
Say "$start done"
