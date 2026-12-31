# Lets our btrfs driver write to one data drive that Linux shares. docs/features/shared-drive.md says how to use it.
# Usage, as administrator: share-drive.ps1 -Label LABEL -Uuid UUID, or share-drive.ps1 -Uuid UUID -Off
param([string]$Label, [Parameter(Mandatory)][string]$Uuid, [switch]$Off)
$ErrorActionPreference = 'Stop'
$Uuid = $Uuid.ToLower()

Add-Type -Namespace Share -Name Disk -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string p, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
public static byte[] Read(int disk, long offset) {
    using (var h = CreateFileW("\\\\.\\PhysicalDrive" + disk, 0x80000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
        if (h.IsInvalid) throw new System.ComponentModel.Win32Exception();
        using (var f = new System.IO.FileStream(h, System.IO.FileAccess.Read)) {
            var b = new byte[4096];
            f.Position = offset;
            f.Read(b, 0, b.Length);
            return b;
        }
    }
}
'@

# Each btrfs partition, with what its first superblock says.
$found = foreach ($p in Get-Partition) {
    $sb = [Share.Disk]::Read($p.DiskNumber, $p.Offset + 65536)
    if ([Text.Encoding]::ASCII.GetString($sb, 0x40, 8) -ne '_BHRfS_M') { continue }
    $id = ([BitConverter]::ToString($sb, 0x20, 16) -replace '-').ToLower().Insert(20, '-').Insert(16, '-').Insert(12, '-').Insert(8, '-')
    $name = [Text.Encoding]::UTF8.GetString($sb, 0x12B, 256).TrimEnd([char]0)
    [pscustomobject]@{ Partition = $p; Uuid = $id; Label = $name; Devices = [BitConverter]::ToUInt64($sb, 0x88) }
}
$drive = @($found | Where-Object Uuid -eq $Uuid)
if ($drive.Count -ne 1) { throw "no btrfs partition has the UUID $Uuid" }
$drive = $drive[0]
$letter = @([IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.DriveFormat -eq 'Btrfs' -and $_.VolumeLabel -ceq $drive.Label })
$root = if ($letter.Count -eq 1) { $letter[0].Name.TrimEnd('\') }
$key = "HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\$Uuid"
if ($Off) {
    # The Windows drive must stay writable. Any other drive that this script shared can go back.
    if ($root -eq $env:SystemDrive) { throw 'this is the drive of the running Windows' }
    if ($null -eq (Get-ItemProperty $key -Name Readonly -ErrorAction SilentlyContinue)) { throw "the btrfs $Uuid was not shared" }
} else {
    if ($drive.Label -cne $Label) { throw "the btrfs $Uuid is called '$($drive.Label)', not '$Label'" }
    if (@($found | Where-Object Label -ceq $Label).Count -ne 1) { throw "more than one btrfs partition is called '$Label'" }
    if ($drive.Devices -ne 1) { throw "this btrfs spans $($drive.Devices) partitions: only a btrfs on one partition can be shared" }
    # Linux root and /usr partitions, from the Discoverable Partitions Specification.
    if ($drive.Partition.GptType -in '{4f68bce3-e8cd-4db1-96e7-fbcaf984b709}', '{8484680c-9521-48c6-9c11-b0720656f69e}') {
        throw 'the partition type says that this is the system of a Linux'
    }

    # Windows shows the drive read-only until now, so look inside, subvolumes such as @ included.
    if (-not $root) { throw "no single drive letter shows the btrfs '$Label'" }
    if ($root -eq $env:SystemDrive -or (Test-Path -LiteralPath "$root\Windows\System32")) { throw 'this is the drive of a Windows' }
    # A Linux root can sit deep in subvolumes, such as @\.snapshots\1\snapshot. Look four folders down.
    $queue = [Collections.Queue]::new()
    $queue.Enqueue(@($root, 0))
    for ($seen = 0; $queue.Count; $seen++) {
        $dir, $depth = $queue.Dequeue()
        # ostree systems, such as Fedora Silverblue, keep etc deeper, but always have ostree\repo.
        foreach ($sign in 'etc\os-release', 'usr\lib\os-release', 'etc\fstab', 'ostree\repo') {
            if (Test-Path -LiteralPath "$dir\$sign") { throw "$dir\$sign exists: this drive holds a Linux system" }
        }
        if ($depth -eq 4) { continue }
        if ($seen -gt 50000) { throw 'too many folders to be sure that no Linux system is inside' }
        $err = $null
        $subs = Get-ChildItem -LiteralPath $dir -Directory -Force -Attributes !ReparsePoint -ErrorAction SilentlyContinue -ErrorVariable err |
            Where-Object { $depth -or $_.Name -notin 'System Volume Information', '$RECYCLE.BIN' }
        if ($err) { throw "can't look into $dir, so can't be sure that no Linux system is inside" }
        foreach ($sub in $subs) { $queue.Enqueue(@($sub.FullName, ($depth + 1))) }
    }
}

if (-not (Test-Path $key)) { New-Item $key | Out-Null }
Set-ItemProperty $key Readonly ([int][bool]$Off) -Type DWord
if ($root) { fsutil volume dismount $root | Out-Null }
if (-not $root -or $LASTEXITCODE) { throw "the setting is saved, but Windows still uses the drive as before: restart Windows" }
"$root ($($drive.Label)) is now $(if ($Off) { 'read-only' } else { 'writable' }) for Windows."

$sid = ([Security.Principal.WindowsIdentity]::GetCurrent()).User.Value
$links = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings' -ErrorAction SilentlyContinue
if (-not $Off -and -not ($links -and $links.$sid)) {
    "Warning: your account has no Linux user. Its new files will belong to nobody in Linux. See docs/permissions.md."
}
