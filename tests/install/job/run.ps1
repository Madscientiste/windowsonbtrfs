# Windows may show the Linux beside it, and then it may read there but must not be able to write.
param([string]$Out)
$ErrorActionPreference = 'Stop'
& {
    "secure boot: $(try { Confirm-SecureBootUEFI } catch { 'none' })"
    "start options: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions)"
    "fast startup: $(Get-Content C:\lab\fast-startup.txt)"
    $links = Get-Item HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings
    foreach ($sid in $links.Property) { "linux user $($links.GetValue($sid)): $((Get-LocalUser -SID $sid).Name)" }
} | Out-File -Encoding ascii "$Out\start.txt"
$linux = @(Get-CimInstance Win32_Volume | Where-Object { $_.Label -eq 'arch' -and $_.FileSystem -ne 'FAT32' })
Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File -Encoding ascii "$Out\volumes.txt"
[IO.File]::WriteAllText('C:\lab\own-disk.txt', 'x')
if ($linux.Count -gt 1) { throw "Windows sees $($linux.Count) volumes named arch" }
if ($linux.Count -eq 0) {
    'Windows does not show the Linux disk' | Out-File -Encoding ascii "$Out\results.txt"
    return
}
$root = $linux[0].DeviceID
$size = ([IO.FileInfo]"${root}photos").Length
if ($size -ne 200MB) { throw "photos has $size bytes" }
$stream = [IO.File]::OpenRead("${root}photos")
try { $hash = [Security.Cryptography.SHA256]::Create().ComputeHash($stream) } finally { $stream.Close() }
$wrote = try { [IO.File]::WriteAllText("${root}from-windows", 'x'); $true } catch { $false }
if ($wrote) { throw 'Windows could write to the Linux disk' }
"read $($hash.Count * 8)-bit hash of photos, and writing was refused" | Out-File -Encoding ascii "$Out\results.txt"
