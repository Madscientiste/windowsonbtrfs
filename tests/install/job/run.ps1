# Windows sees the Linux beside it: it may read there, and must not be able to write.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$linux = @(Get-CimInstance Win32_Volume | Where-Object { $_.Label -eq 'arch' -and $_.FileSystem -ne 'FAT32' })
Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File -Encoding ascii "$Out\volumes.txt"
if ($linux.Count -ne 1) { throw "Windows sees $($linux.Count) volumes named arch, not 1" }
$root = $linux[0].DeviceID
$size = ([IO.FileInfo]"${root}photos").Length
if ($size -ne 200MB) { throw "photos has $size bytes" }
$stream = [IO.File]::OpenRead("${root}photos")
try { $hash = [Security.Cryptography.SHA256]::Create().ComputeHash($stream) } finally { $stream.Close() }
$wrote = try { [IO.File]::WriteAllText("${root}from-windows", 'x'); $true } catch { $false }
if ($wrote) { throw 'Windows could write to the Linux disk' }
"read $($hash.Count * 8)-bit hash of photos, and writing was refused" | Out-File -Encoding ascii "$Out\results.txt"
[IO.File]::WriteAllText('C:\lab\own-disk.txt', 'x')
