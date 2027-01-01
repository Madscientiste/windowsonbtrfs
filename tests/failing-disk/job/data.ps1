# A second btrfs disk. One block of fixed.bin can't be written, and later the host makes the disk refuse every write.
# Says over the serial port what Windows answers when it is asked to save, lock and let go of that volume.
param([string]$Key, $Port)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Lab -Name Volume -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sd, uint how, uint flags, IntPtr template);
[DllImport("kernel32.dll", SetLastError = true)]
static extern bool FlushFileBuffers(Microsoft.Win32.SafeHandles.SafeFileHandle file);
[DllImport("kernel32.dll", SetLastError = true)]
static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle file, uint code, IntPtr a, int b, IntPtr c, int d, out int e, IntPtr f);
// 0, or the number of the error.
public static int Ask(string volume, string what) {
    int done;
    using (var v = CreateFile(@"\\.\" + volume, 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
        if (v.IsInvalid) return Marshal.GetLastWin32Error();
        uint code = what == "lock" ? 0x90018u : 0x90020u;
        bool ok = what == "flush" ? FlushFileBuffers(v) : DeviceIoControl(v, code, IntPtr.Zero, 0, IntPtr.Zero, 0, out done, IntPtr.Zero);
        return ok ? 0 : Marshal.GetLastWin32Error();
    }
}
'@
function Ask($what) {
    # Another program can have a file open for a moment, and no volume can be locked then: error 5.
    for ($i = 0; $i -lt 50; $i++) {
        $code = [Lab.Volume]::Ask($d, $what)
        if ($code -ne 5) { break }
        Start-Sleep -Milliseconds 200
    }
    if ($code) { "no, error $code" } else { 'yes' }
}
function Find-Drive { [IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'LABDATA' } }
for ($i = 0; $i -lt 60 -and -not ($drive = Find-Drive); $i++) { Start-Sleep 1 }
if (-not $drive) { throw 'the second disk has no drive letter' }
$d = $drive.Name.TrimEnd('\')

# Changed in memory, so that no write of the program itself can get the error. Windows sees such a change once the view
# is gone. Dispose() on the view would also flush it.
$map = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile("$d\fixed.bin", 'Open')
$view = $map.CreateViewAccessor()
$data = New-Object byte[] 65536
$view.WriteArray(0, $data, 0, $data.Length)
$view.SafeMemoryMappedViewHandle.Dispose()
$Port.Write("`nFLUSH $(Ask flush)`n")
$map.Dispose()

$Port.Write("`nREFUSE`n")
# Until Windows gives up on the volume, and says error 19 (write protected) to every save.
for ($i = 0; $i -lt 600; $i++) {
    try {
        $file = New-Object IO.FileStream "$d\$i.bin", 'Create', 'Write'
        try { $file.Write($data, 0, $data.Length); $file.Flush($true) } finally { $file.Close() }
    } catch {
        if (-not $lost) { $lost = "$d\$i.bin"; $Port.Write("`nFAILED $i`n") }
        if (($_.Exception.GetBaseException().HResult -band 0xFFFF) -eq 19) { break }
    }
    Start-Sleep -Milliseconds 200
}
$Port.Write("`nLOCK $(Ask lock)`n")
# Somebody must still be able to let go of a broken disk. Windows then mounts it again, read-only this time.
Set-ItemProperty $Key Readonly 1 -Type DWord
$Port.Write("`nDISMOUNT $(Ask dismount)`n")
for ($i = 0; $i -lt 60; $i++) {
    try { [IO.File]::WriteAllText("$d\new.txt", 'x') } catch { $why = $_.Exception.InnerException.Message }
    if ([IO.File]::Exists("$d\fixed.bin") -and -not [IO.File]::Exists($lost)) { break }
    Start-Sleep 1
}
$Port.Write("`nMOUNTED-AGAIN after $i s, a write says: $why`n")
$Port.Write("`nREADONLY-LOCK $(Ask lock)`n")
$Port.Write("`nEND`n")
