// What Windows' own tools can't do: btrfs subvolumes, and a file inside a link. With the rights of the user who runs it.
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

    [StructLayout(LayoutKind.Sequential)]
    struct Name { public ushort Length, Room; public IntPtr Text; }

    [StructLayout(LayoutKind.Sequential)]
    struct Place { public int Size; public IntPtr Folder, Name; public uint Flags; public IntPtr Security, Quality; }

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);

    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle file, IntPtr e, IntPtr apc, IntPtr context, ref Status status, uint code, byte[] input, int inputSize, byte[] output, int outputSize);

    [DllImport("ntdll")]
    static extern int NtCreateFile(out SafeFileHandle file, uint access, ref Place place, ref Status status, IntPtr size, uint attributes, uint share, uint how, uint options, IntPtr extra, uint extraSize);

    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file, int kind, ref byte value, int size);

    // The file is half deleted until this handle closes. Until then, nobody can open it.
    public static SafeFileHandle HoldDeleted(string file)
    {
        var handle = Open(file, 0x10000);
        byte yes = 1;
        if (!SetFileInformationByHandle(handle, 4, ref yes, 1)) throw new Win32Exception();
        return handle;
    }

    static SafeFileHandle Open(string folder, uint access)
    {
        // 7: share all. 3: it exists. The flags open a folder, or a link itself.
        var handle = CreateFileW(folder, access, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero);
        if (handle.IsInvalid) throw new Win32Exception();
        return handle;
    }

    // The structs in btrfsioctl.h end with the length of the name, and the name.
    static void Ask(string parent, uint code, byte[] start, string name)
    {
        using (var folder = Open(parent, 4))
        {
            var text = Encoding.Unicode.GetBytes(name);
            var input = new byte[start.Length + 2 + text.Length + 8];
            start.CopyTo(input, 0);
            BitConverter.GetBytes((ushort)text.Length).CopyTo(input, start.Length);
            text.CopyTo(input, start.Length + 2);
            var status = new Status();
            var error = NtFsControlFile(folder, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, ref status, code, input, input.Length, null, 0);
            if (error < 0) throw new IOException("the driver said no: " + error.ToString("x8"));
        }
    }

    public static void Subvolume(string parent, string name)
    {
        Ask(parent, 0x002220a9, new byte[8], name);
    }

    // A read-only snapshot of any subvolume.
    public static void Snapshot(string source, string parent, string name)
    {
        using (var from = Open(source, 0x20))
        {
            var start = new byte[16];
            BitConverter.GetBytes(from.DangerousGetHandle().ToInt64()).CopyTo(start, 0);
            start[8] = 1;
            Ask(parent, 0x002220ad, start, name);
        }
    }

    // Makes a file in the folder itself, also when that folder is a link to another one.
    public static void FileIn(string link, string name)
    {
        using (var folder = Open(link, 2))
        {
            var text = Marshal.StringToHGlobalUni(name);
            var size = (ushort)(2 * name.Length);
            var held = GCHandle.Alloc(new Name { Length = size, Room = size, Text = text }, GCHandleType.Pinned);
            var place = new Place { Size = Marshal.SizeOf(typeof(Place)), Folder = folder.DangerousGetHandle(), Name = held.AddrOfPinnedObject(), Flags = 0x40 };
            var status = new Status();
            SafeFileHandle file;
            // Write and wait, share all, make a new file.
            var error = NtCreateFile(out file, 0x40100000, ref place, ref status, IntPtr.Zero, 0x80, 7, 2, 0x60, IntPtr.Zero, 0);
            held.Free();
            Marshal.FreeHGlobal(text);
            if (error < 0) throw new IOException("no file in the link: " + error.ToString("x8"));
            file.Close();
        }
    }
}
