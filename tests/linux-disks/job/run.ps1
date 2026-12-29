# Looks at the Linux disk with an administrator, and with an account that Linux does not know. Every line of
# results.txt is compared with expected.txt.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$lines = [Collections.Generic.List[string]]::new()

Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File "$Out\volumes.txt"
Get-PnpDevice | Where-Object { $_.InstanceId -like 'BTRFS\*' } | Format-List * | Out-File "$Out\devices.txt"
$lines.Add("readonly rule: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs).Readonly)")

$linux = @(Get-CimInstance Win32_Volume | Where-Object Label -eq 'linuxdata')
$lines.Add("volumes named linuxdata: $($linux.Count)")
$letters = @(Get-Partition | Where-Object { $_.Guid -like '{8e3d3a1c-1d6b-4c55-9f3a-7e1b5c2d0a0*}' } | ForEach-Object {
    if ($_.DriveLetter -and $_.DriveLetter -ne [char]0) { $_.DriveLetter } })
$lines.Add("partitions: $(@(Get-Partition | Where-Object { $_.Guid -like '{8e3d3a1c-*' }).Count), with a drive letter: $($letters.Count)")
# Windows sets a new device up in the background, and only then is it without a problem.
$device = @(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains 'BtrfsDataVolume' })
"devices at logon: $($device.Status -join ' ')" | Out-File "$Out\device-wait.txt"
for ($i = 0; $i -lt 60 -and @($device | Where-Object Status -ne 'OK').Count; $i++) {
    Start-Sleep 5
    $device = @(Get-PnpDevice -PresentOnly | Where-Object { $_.HardwareID -contains 'BtrfsDataVolume' })
}
"devices after $(5 * $i) s: $($device.Status -join ' ')" | Out-File -Append "$Out\device-wait.txt"
Copy-Item C:\Windows\INF\setupapi.dev.log "$Out\"
$lines.Add("devices: $($device.Count), status: $($device.Status -join ' ')")
if ($linux.Count -ne 1 -or -not $linux[0].DriveLetter) {
    [IO.File]::WriteAllLines("$Out\results.txt", [string[]]$lines)
    throw 'no single drive for the Linux disk'
}
$d = $linux[0].DriveLetter
fsutil fsinfo volumeinfo $d | Out-File "$Out\volumeinfo.txt"
$lines.Add("read-only volume: $([bool](Select-String -Quiet 'Is ReadOnly' "$Out\volumeinfo.txt"))")
$lines.Add("top folders: $((Get-ChildItem -Force "$d\" | Where-Object Name -ne 'System Volume Information' | Sort-Object Name).Name -join ' ')")
$lines.Add("hostname: $([IO.File]::ReadAllText("$d\root\etc\hostname").Trim())")
$lines.Add("public: $([IO.File]::ReadAllText("$d\home\shared\public.txt").Trim())")
$lines.Add("private, as administrator: $([IO.File]::ReadAllText("$d\home\ada\private.txt").Trim())")
$hash = (Get-FileHash "$d\home\ada\photos.bin").Hash.ToLower()
$lines.Add("photos.bin: $(if ($hash -eq (Get-Content "$job\photos.txt").Trim()) { 'same hash as in Linux' } else { "hash $hash" })")
$lines.Add("last file, only in Linux's log: $(if (Test-Path "$d\home\ada\last.txt") { 'shown' } else { 'not shown' })")
$link = Get-Item -Force "$d\home\ada\link-to-notes"
$lines.Add("link: $($link.LinkType) to $($link.Target)")

# Names that Windows refuses: what a listing shows, and which ones open. .NET refuses such names itself.
Add-Type -Namespace L -Name W -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindFirstFileW(string p, byte[] d);
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool FindNextFileW(IntPtr h, byte[] d);
[DllImport("kernel32.dll")] static extern bool FindClose(IntPtr h);
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string p, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
public static string[] List(string dir) {
    var names = new System.Collections.Generic.List<string>();
    var d = new byte[592];
    IntPtr h = FindFirstFileW(dir + "\\*", d);
    do { var n = System.Text.Encoding.Unicode.GetString(d, 44, 520); n = n.Substring(0, n.IndexOf('\0')); if (n != "." && n != "..") names.Add(n); } while (FindNextFileW(h, d));
    FindClose(h);
    names.Sort(StringComparer.Ordinal);
    return names.ToArray();
}
public static string Read(string path) {
    var f = CreateFileW(path, 0x80000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero);
    if (f.IsInvalid) return "refused, error " + Marshal.GetLastWin32Error();
    using (var s = new System.IO.StreamReader(new System.IO.FileStream(f, System.IO.FileAccess.Read))) return s.ReadToEnd();
}
'@
$odd = "\\?\$d\home\ada\odd"
foreach ($name in [L.W]::List($odd)) { $lines.Add("odd [$name]: $([L.W]::Read("$odd\$name"))") }

# Every write must be refused, even for an administrator.
$writes = [ordered]@{
    'new file' = { [IO.File]::WriteAllText("$d\home\shared\new.txt", 'x') }
    'new file at the top' = { [IO.File]::WriteAllText("$d\new.txt", 'x') }
    'new folder' = { [IO.Directory]::CreateDirectory("$d\home\new") | Out-Null }
    'append' = { [IO.File]::AppendAllText("$d\home\shared\public.txt", 'x') }
    'open for writing' = { [IO.File]::Open("$d\home\shared\public.txt", 'Open', 'Write').Close() }
    'delete' = { [IO.File]::Delete("$d\home\shared\public.txt") }
    'rename' = { [IO.File]::Move("$d\home\shared\public.txt", "$d\home\shared\moved.txt") }
    'attributes' = { [IO.File]::SetAttributes("$d\home\shared\public.txt", 'Hidden') }
    'times' = { [IO.File]::SetLastWriteTime("$d\home\shared\public.txt", [datetime]'2000-01-01') }
    'permissions' = { $acl = Get-Acl "$d\home\shared\public.txt"; Set-Acl "$d\home\shared\public.txt" $acl }
    'new link' = { New-Item -ItemType HardLink -Path "$d\home\shared\hard.txt" -Target "$d\home\shared\public.txt" | Out-Null }
    'label' = { (New-Object IO.DriveInfo $d).VolumeLabel = 'changed' }
}
foreach ($w in $writes.GetEnumerator()) {
    $done = try { & $w.Value; $true } catch { $false }
    $lines.Add("write, $($w.Key): $(if ($done) { 'DONE' } else { 'refused' })")
}
$lines.Add("label after: $((New-Object IO.DriveInfo $d).VolumeLabel)")

# An account that Linux does not know: Linux's mode decides for it.
$password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
New-LocalUser stranger -Password $password | Out-Null
Add-LocalGroupMember -SID S-1-5-32-545 -Member stranger
New-Item -ItemType Directory -Force C:\lab\results | Out-Null
icacls C:\lab\results /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
Copy-Item "$job\as-stranger.ps1" C:\lab\as-stranger.ps1
Start-Process powershell.exe -Credential (New-Object PSCredential 'stranger', $password) -WorkingDirectory C:\ -Wait `
    -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\as-stranger.ps1 $($d[0])"
foreach ($line in Get-Content C:\lab\results\stranger.txt) { $lines.Add("stranger, $line") }

[IO.File]::WriteAllText("$Out\results.txt", (($lines -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))
