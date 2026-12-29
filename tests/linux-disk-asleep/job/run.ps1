# See test.sh. Every line of log.txt is compared with expected.txt.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$marker = 'C:\lab\hibernating'
function Say($line) {
    Add-Content "$Out\log.txt" $line -Encoding Ascii
    # Hibernation does not save what Windows still holds back for this disk.
    Write-VolumeCache $Out.Substring(0, 1)
}
function Linux-Drive {
    for ($i = 0; $i -lt 60; $i++) {
        $found = [IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'linuxdata' } | Select-Object -First 1
        if ($found) { return $found.Name.TrimEnd('\') }
        Start-Sleep 2
    }
    throw 'no drive for the Linux disk'
}
function Try-Write($d) { try { [IO.File]::WriteAllText("$d\by-windows.txt", 'x'); 'DONE' } catch { 'refused' } }

if (Test-Path $marker) {
    Remove-Item $marker
    Say 'FRESH'
    return
}

Add-Type -Namespace L -Name Raw -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string p, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
[DllImport("kernel32.dll", SetLastError = true)] static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle h, uint code, byte[] i, int il, byte[] o, int ol, out int r, IntPtr v);
[DllImport("kernel32.dll", SetLastError = true)] static extern bool SetFilePointerEx(Microsoft.Win32.SafeHandles.SafeFileHandle h, long to, IntPtr n, uint how);
[DllImport("kernel32.dll", SetLastError = true)] static extern bool WriteFile(Microsoft.Win32.SafeHandles.SafeFileHandle h, byte[] b, int l, out int w, IntPtr v);
public static string[] Try(string drive) {
    int n;
    using (var h = CreateFileW("\\\\.\\" + drive, 0xC0000000, 3, IntPtr.Zero, 3, 0x20000000, IntPtr.Zero)) {
        if (h.IsInvalid) return new[] { "not opened, error " + Marshal.GetLastWin32Error() };
        for (int i = 0; !DeviceIoControl(h, 0x90018, null, 0, null, 0, out n, IntPtr.Zero); i++) { // FSCTL_LOCK_VOLUME
            if (i == 30) return new[] { "not locked, error " + Marshal.GetLastWin32Error() };
            System.Threading.Thread.Sleep(1000);
        }
        SetFilePointerEx(h, 20480, IntPtr.Zero, 0);
        var write = WriteFile(h, new byte[4096], 4096, out n, IntPtr.Zero) ? "DONE" : "refused, error " + Marshal.GetLastWin32Error();
        // DEVICE_MANAGE_DATA_SET_ATTRIBUTES with one range, for DeviceDsmAction_Trim.
        var trim = new byte[48];
        BitConverter.GetBytes(28).CopyTo(trim, 0);
        BitConverter.GetBytes(1).CopyTo(trim, 4);
        BitConverter.GetBytes(32).CopyTo(trim, 20);
        BitConverter.GetBytes(16).CopyTo(trim, 24);
        BitConverter.GetBytes(900L << 20).CopyTo(trim, 32);
        BitConverter.GetBytes(1L << 20).CopyTo(trim, 40);
        var trimmed = DeviceIoControl(h, 0x2D9404, trim, trim.Length, null, 0, out n, IntPtr.Zero) ? "DONE" : "refused, error " + Marshal.GetLastWin32Error();
        return new[] { "raw write: " + write, "trim: " + trimmed };
    }
}
'@
foreach ($line in [L.Raw]::Try((Linux-Drive))) { Say $line }

# Only the key of the volume itself may allow writes. The volume reads the rules when Windows mounts it.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs Readonly 0 -Type DWord
Start-Sleep 3
fsutil volume dismount (Linux-Drive) | Out-Null
$d = Linux-Drive
Say "write with Readonly 0 for the driver: $(Try-Write $d)"
Say "notes before: $([IO.File]::ReadAllText("$d\notes.txt").Trim())"

New-Item -ItemType Directory -Force C:\lab | Out-Null
# Fast Startup would turn a normal shutdown into a hibernation too.
reg add 'HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power' /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null
powercfg /h on
if ($LASTEXITCODE) { Say 'NO-HIBERFILE'; throw 'powercfg /h on failed' }
powercfg /h /type full
New-Item -ItemType File -Force $marker | Out-Null
Write-VolumeCache C

# A program that keeps a file open during sleep, and has read only its start.
$open = [IO.File]::Open("$d\big.bin", 'Open', 'Read', 'ReadWrite, Delete')
$buf = New-Object byte[] 65536
$open.Read($buf, 0, $buf.Length) | Out-Null
Say 'READY'
$before = Get-Date
shutdown /h
# shutdown /h can return before Windows goes down.
while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
Remove-Item $marker
Say 'RESUMED'

$d = Linux-Drive
Say "notes after: $([IO.File]::ReadAllText("$d\notes.txt").Trim())"
Say "new file: $([IO.File]::ReadAllText("$d\new.txt").Trim())"
Say "old name: $(if (Test-Path "$d\old-name.txt") { 'still shown' } else { 'gone' })"
$big = [IO.File]::ReadAllBytes("$d\big.bin")
$text = [Text.Encoding]::ASCII.GetBytes("a new big file`n")
$wrong = 0
for ($i = 0; $i -lt $big.Length; $i += 40009) { if ($big[$i] -ne $text[$i % $text.Length]) { $wrong++ } }
Say "big file: $($big.Length) bytes, $(if ($wrong) { "$wrong wrong" } else { 'all new' })"
foreach ($at in 0, 40000000) { # Windows still has the start in memory
    Say "file that was open, at $($at): $(try { $open.Position = $at; $open.Read($buf, 0, $buf.Length) | Out-Null; "read $($buf[0])" } catch { 'refused' })"
}
Say "write after sleep: $(Try-Write $d)"
