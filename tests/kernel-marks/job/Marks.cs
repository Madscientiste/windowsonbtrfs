using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

// Extended attributes: small named values beside a file. Names that start with $Kernel. belong to Windows' kernel.
public static class Marks {
    [DllImport("ntdll")] static extern uint NtSetEaFile(SafeFileHandle file, long[] status, byte[] data, int size);
    [DllImport("ntdll")] static extern uint NtQueryEaFile(SafeFileHandle file, long[] status, byte[] data, int size,
        bool single, IntPtr names, int namesSize, IntPtr index, bool restart);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string name, uint access, int share, IntPtr sd, int mode, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool AreShortNamesEnabled(SafeFileHandle file, out bool enabled);

    static SafeFileHandle Open(string path, uint access = 0x120089) {
        var file = CreateFileW(path, access, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero);
        if (file.IsInvalid) throw new IOException(path + ": error " + Marshal.GetLastWin32Error());
        return file;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Name { public ushort Length, Max; public IntPtr Text; }
    [StructLayout(LayoutKind.Sequential)]
    struct Attributes { public int Size; public IntPtr Root, Name; public uint Flags; public IntPtr Security, Quality; }
    [DllImport("ntdll")] static extern uint NtCreateFile(out SafeFileHandle file, uint access, ref Attributes attributes, long[] status,
        IntPtr size, uint flags, uint share, uint mode, uint options, byte[] marks, int marksSize);

    static byte[] Entry(string name, int size) {
        var entry = new List<byte> { 0, 0, 0, 0, 0, (byte)name.Length, (byte)size, (byte)(size >> 8) };
        entry.AddRange(Encoding.ASCII.GetBytes(name));
        entry.Add(0);
        for (int i = 0; i < size; i++) entry.Add((byte)'a');
        return entry.ToArray();
    }

    public static string Set(string path, string name, int size) {
        var entry = Entry(name, size);
        using (var file = Open(path, 0x12019F))
            return "0x" + NtSetEaFile(file, new long[2], entry, entry.Length).ToString("X8");
    }

    // Empty the file and give it one mark, in a single call. mode: 2 makes a new file, 5 empties or makes it.
    public static string Create(string path, string mark, uint mode) {
        var full = @"\??\" + path;
        var name = new Name { Length = (ushort)(full.Length * 2), Max = (ushort)(full.Length * 2), Text = Marshal.StringToHGlobalUni(full) };
        var at = Marshal.AllocHGlobal(Marshal.SizeOf(name));
        Marshal.StructureToPtr(name, at, false);
        var attributes = new Attributes { Size = Marshal.SizeOf(typeof(Attributes)), Name = at, Flags = 0x40 };
        var entry = Entry(mark, 1);
        SafeFileHandle file;
        uint result = NtCreateFile(out file, 0x12019F, ref attributes, new long[2], IntPtr.Zero, 0x80, 7, mode, 0x60, entry, entry.Length);
        if (result == 0) file.Dispose();
        Marshal.FreeHGlobal(at);
        Marshal.FreeHGlobal(name.Text);
        return "0x" + result.ToString("X8");
    }

    public static string[] List(string path) {
        var data = new byte[65536];
        using (var file = Open(path))
            if (NtQueryEaFile(file, new long[2], data, data.Length, false, IntPtr.Zero, 0, IntPtr.Zero, true) != 0) return new string[0];
        var names = new List<string>();
        for (int at = 0; ; ) {
            names.Add(Encoding.ASCII.GetString(data, at + 8, data[at + 5]));
            int next = BitConverter.ToInt32(data, at);
            if (next == 0) return names.ToArray();
            at += next;
        }
    }

    public static string ShortNames(string path) {
        bool enabled;
        using (var file = Open(path))
            return AreShortNamesEnabled(file, out enabled) ? enabled.ToString() : "error " + Marshal.GetLastWin32Error();
    }
}
