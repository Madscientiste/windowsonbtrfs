# Reads many files of C:, and all files of the damaged disk. Then asks the driver how many index blocks Rust checked.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$driver = Add-Type -PassThru -Name Driver -Namespace Lab -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sd, uint how, uint flags, IntPtr template);
[DllImport("ntdll.dll")]
static extern int NtFsControlFile(Microsoft.Win32.SafeHandles.SafeFileHandle h, IntPtr e, IntPtr a, IntPtr c, IntPtr[] io, uint code, IntPtr i, int il, byte[] o, int ol);
public static string Checks(string folder) {
    using (var h = CreateFileW(folder, 0x80, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero)) {
        var o = new byte[64];
        if (h.IsInvalid) throw new System.ComponentModel.Win32Exception();
        int status = NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new IntPtr[2], 0x22212E, IntPtr.Zero, 0, o, 64); // FSCTL_BTRFS_GET_CORE_CHECKS
        if (status != 0) throw new Exception("the driver answers 0x" + status.ToString("X8"));
        return "checked " + BitConverter.ToUInt64(o, 0) + " refused " + BitConverter.ToUInt64(o, 8) + " last " +
            BitConverter.ToUInt64(o, 16) + " " + System.Text.Encoding.ASCII.GetString(o, 24, 40).TrimEnd('\0');
    }
}
'@
Get-CimInstance Win32_Volume | Format-Table DriveLetter, Label, FileSystem, DeviceID | Out-File "$Out\volumes.txt"
$found = @(Get-ChildItem -Recurse -Force -File C:\Windows -ErrorAction SilentlyContinue).Count
"C: files $found $($driver::Checks('C:\'))" | Out-File -Encoding ascii "$Out\results.txt"
for ($i = 0; $i -lt 30; $i++) {
    $disk = Get-CimInstance Win32_Volume | Where-Object Label -eq 'COREDATA'
    if ($disk) { break }
    Start-Sleep 2
}
if (-not $disk) { throw 'Windows does not show the second disk' }
$right = 0
foreach ($n in 1..300) {
    if ([IO.File]::ReadAllText("$($disk.DeviceID)file $n.txt") -eq "text $n`n") { $right++ }
}
"DAMAGED files $right $($driver::Checks($disk.DeviceID))" | Out-File -Append -Encoding ascii "$Out\results.txt"
