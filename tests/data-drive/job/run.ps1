# Data-drive test, run inside the Windows VM by the lab runner.
# Phase 1 installs WinBtrfs, or lets our own driver write to the disk, and reboots. Phase 2 reads the seed files Linux wrote, then
# writes, renames, deletes, links and snapshots files on the btrfs drive. Every result goes
# to $Out; the host checks the drive itself afterwards with verify.sh.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$phaseFile = "$job\phase.txt"
$phase = if (Test-Path $phaseFile) { [int](Get-Content $phaseFile) } else { 1 }

function Hash-Tree($root, $file) {
    $lines = Get-ChildItem -LiteralPath $root -Recurse -File | Sort-Object FullName | ForEach-Object {
        $rel = $_.FullName.Substring($root.Length + 1).Replace('\', '/')
        '{0}  {1}' -f (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLower(), $rel
    }
    # UTF-8 without a byte-order mark, with LF, so Linux can compare it line by line.
    [System.IO.File]::WriteAllText($file, (($lines -join "`n") + "`n"), [System.Text.UTF8Encoding]::new($false))
}

if ($phase -eq 1) {
    Get-ComputerInfo -Property OsName, OsBuildNumber, OsVersion | Format-List | Out-File "$Out\os.txt"
    if (-not (Get-Service btrfs -ErrorAction SilentlyContinue)) {
        & "$job\winbtrfs\install-winbtrfs.ps1" -Out $Out
    } else {
        # Our installer lets Windows write to its own btrfs only, and this disk is there to be written.
        $key = "HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\$((Get-Content "$job\uuid.txt").Trim())"
        New-Item -Force $key | Out-Null
        Set-ItemProperty $key Readonly 0 -Type DWord
    }
    '2' | Set-Content $phaseFile
    New-Item -ItemType File "$job\reboot" | Out-Null
    return
}

# Phase 2: the driver is loaded after the reboot.
Get-Service btrfs | Format-List | Out-File "$Out\service.txt"
driverquery /v | Select-String -Pattern 'btrfs' | Out-File -Append "$Out\service.txt"
Get-Volume | Format-Table -AutoSize | Out-String -Width 200 | Out-File "$Out\volumes.txt"
mountvol | Out-File -Append "$Out\volumes.txt"
# WinBtrfs volumes are missing from the storage APIs behind Disk Management, so look at
# the drive letters themselves.
$drives = [System.IO.DriveInfo]::GetDrives() | Where-Object IsReady
$drives | Format-Table Name, DriveFormat, VolumeLabel, TotalSize | Out-File -Append "$Out\volumes.txt"
$drive = $drives | Where-Object VolumeLabel -eq 'LABBTRFS' | Select-Object -First 1
if (-not $drive) { throw 'the btrfs volume LABBTRFS has no drive letter' }
$d = $drive.Name.TrimEnd('\')
"drive: $d format: $($drive.DriveFormat)" | Out-File -Append "$Out\volumes.txt"
fsutil fsinfo volumeinfo $d | Out-File "$Out\volumeinfo.txt"

# 1. Read what Linux wrote.
Hash-Tree "$d\seed" "$Out\seed-read.sha256"

# 2. Write new files of awkward sizes, from a fixed random seed.
$w = "$d\win"
New-Item -ItemType Directory -Force $w | Out-Null
$rng = [System.Random]::new(42)
foreach ($size in 0, 1, 4095, 4096, 4097, 65536, 1048577, 67108864, 314572800) {
    $buf = New-Object byte[] $size
    $rng.NextBytes($buf)
    [System.IO.File]::WriteAllBytes("$w\rand-$size.bin", $buf)
}
# Text that compresses well, in a folder with Windows compression turned on.
New-Item -ItemType Directory -Force "$w\compressed" | Out-Null
compact /c "$w\compressed" | Out-File "$Out\compact.txt"
$line = 'btrfs on windows, the same line again and again. '
[System.IO.File]::WriteAllText("$w\compressed\text.txt", ($line * 200000))
# Copy the seed tree, then rename and delete inside the copy.
Copy-Item -Recurse "$d\seed" "$w\copy"
Rename-Item "$w\copy\small" "$w\copy\small-renamed"
Get-ChildItem "$w\copy" -File | Select-Object -First 1 | Remove-Item
# A Unicode name, a hard link and an alternate data stream.
[System.IO.File]::WriteAllText("$w\cafe-$([char]0x00E9)-$([char]0x6F22).txt", 'unicode name')
New-Item -ItemType HardLink -Path "$w\hardlink.bin" -Target "$w\rand-4096.bin" | Out-Null
Set-Content -Path "$w\rand-1.bin" -Stream extra -Value 'stream data'
(Get-Content -Path "$w\rand-1.bin" -Stream extra) | Out-File "$Out\ads-read.txt"

# 3. A subvolume and a snapshot, through WinBtrfs's shell extension.
$shell = "$job\winbtrfs\amd64\shellbtrfs.dll"
Start-Process rundll32.exe -ArgumentList "`"$shell`",CreateSubvol $d\subvol" -Wait
if (Test-Path "$d\subvol") { [System.IO.File]::WriteAllText("$d\subvol\in-subvol.txt", 'inside the subvolume') }
Start-Process rundll32.exe -ArgumentList "`"$shell`",CreateSnapshot $d\subvol $d\snap" -Wait
"subvol exists: $(Test-Path $d\subvol)  snapshot exists: $(Test-Path $d\snap\in-subvol.txt)" | Out-File "$Out\subvol.txt"

Hash-Tree $w "$Out\win-written.sha256"
Write-VolumeCache $d.TrimEnd(':') -ErrorAction SilentlyContinue
"phase 2 done" | Out-File "$Out\done.txt"
