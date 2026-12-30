# Makes files with 1 MB reserved, as Windows' Store does, and deletes them before that space is used, some while they are
# still open. The disk check after the cut and after the next start must find no space that belongs to a deleted file.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class Reserve {
    [StructLayout(LayoutKind.Sequential)] struct Name { public ushort Length, Max; public IntPtr Text; }
    [StructLayout(LayoutKind.Sequential)] struct Attributes { public int Length; public IntPtr Root, Name; public uint Flags; public IntPtr Security, Quality; }
    [DllImport("ntdll.dll")] static extern int NtCreateFile(out SafeFileHandle file, uint access, ref Attributes a, IntPtr[] status,
        ref long allocation, uint attributes, uint share, uint disposition, uint options, IntPtr ea, uint eaLength);
    public static SafeFileHandle Create(string path, long size) {
        string full = "\\??\\" + path;
        var name = new Name { Length = (ushort)(full.Length * 2), Max = (ushort)(full.Length * 2), Text = Marshal.StringToHGlobalUni(full) };
        IntPtr p = Marshal.AllocHGlobal(Marshal.SizeOf(name));
        Marshal.StructureToPtr(name, p, false);
        var a = new Attributes { Length = Marshal.SizeOf(typeof(Attributes)), Name = p, Flags = 0x40 };
        SafeFileHandle file;
        int s = NtCreateFile(out file, 0x120116 | 0x10000 | 0x100000, ref a, new IntPtr[2], ref size, 0x80, 7, 2, 0x60, IntPtr.Zero, 0);
        if (s != 0) throw new Exception("NtCreateFile " + s.ToString("x"));
        return file;
    }
}
'@

function Change {
    $open = foreach ($i in 1..99) { # the last 9 are kept
        $file = [Reserve]::Create("$Dir\$i", 1MB)
        $length = 0, 100, 10000 # empty, small enough to be stored beside its name, and larger
        if ($length = $length[$i % 3]) {
            $stream = New-Object IO.FileStream $file, 'Write'
            $stream.Write((New-Object byte[] $length), 0, $length)
            $stream.Flush($true)
        }
        $file
    }
    Write-VolumeCache C
    foreach ($i in 1..60) { $open[$i - 1].Close(); [IO.File]::Delete("$Dir\$i") }
    # These are still open when the power goes, so the driver deletes them at the next start.
    foreach ($i in 61..90) { [IO.File]::Delete("$Dir\$i") }
    Write-VolumeCache C
    Ready
    Start-Sleep 600
}

function Check {
    Must 'the driver saves again after the cut' { # it cleans up at its first save
        'x' | Set-Content "$Dir\second.txt"
        Write-VolumeCache C
    }
}
