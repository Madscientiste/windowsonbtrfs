// Makes a btrfs subvolume, with the rights of the user who runs it.
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

public static class Btrfs
{
    [StructLayout(LayoutKind.Sequential)]
    struct Status { public IntPtr Code, Information; }

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);

    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle file, IntPtr e, IntPtr apc, IntPtr context, ref Status status, uint code, byte[] input, int inputSize, byte[] output, int outputSize);

    public static void Subvolume(string parent, string name)
    {
        // 4: make a folder. 7: share all. 3: it exists. The flags open a folder, or a link itself.
        using (var folder = CreateFileW(parent, 4, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero))
        {
            if (folder.IsInvalid) throw new Win32Exception();
            // btrfs_create_subvol in btrfsioctl.h: read-only, posix, then the name with its length.
            var text = Encoding.Unicode.GetBytes(name);
            var input = new byte[Math.Max(16, 10 + text.Length)];
            BitConverter.GetBytes((ushort)text.Length).CopyTo(input, 8);
            text.CopyTo(input, 10);
            var status = new Status();
            var error = NtFsControlFile(folder, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, ref status, 0x002220a9, input, input.Length, null, 0);
            if (error < 0) throw new IOException("the driver made no subvolume: " + error.ToString("x8"));
        }
    }
}
