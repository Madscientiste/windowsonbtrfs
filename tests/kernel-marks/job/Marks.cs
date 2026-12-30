using System;
using System.Collections.Generic;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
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
    [DllImport("kernel32", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle file, uint code, byte[] input, int inputSize, byte[] output, int outputSize, out int got, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetCachedSigningLevel(IntPtr[] sources, uint count, uint flags, SafeFileHandle target);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool GetCachedSigningLevel(SafeFileHandle file, out uint flags, out uint level, byte[] thumbprint, ref uint size, out uint algorithm);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateHardLinkW(string link, string existing, IntPtr security);
    [DllImport("ktmw32", SetLastError = true)]
    static extern IntPtr CreateTransaction(IntPtr security, IntPtr unit, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32", SetLastError = true)] static extern bool CommitTransaction(IntPtr transaction);
    [DllImport("ktmw32", SetLastError = true)] static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileTransactedW(string name, uint access, int share, IntPtr security, int mode, uint flags,
        IntPtr template, IntPtr transaction, IntPtr version, IntPtr extended);

    static SafeFileHandle Open(string path, uint access = 0x120089, int mode = 3) {
        var file = CreateFileW(path, access, 7, IntPtr.Zero, mode, 0x02200000, IntPtr.Zero);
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

    // Two entries in one list, as user.EA holds them.
    static byte[] List2(string a, string b) {
        var first = new List<byte>(Entry(a, 1));
        while (first.Count % 4 != 0) first.Add(0);
        var all = first.ToArray();
        BitConverter.GetBytes(all.Length).CopyTo(all, 0);
        var list = new List<byte>(all);
        list.AddRange(Entry(b, 1));
        return list.ToArray();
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

    // NtQueryEaFile with a list of names: its status, then each entry returned as name=value length.
    public static string Query(string path, params string[] names) {
        var list = new List<byte>();
        for (int i = 0; i < names.Length; i++) {
            var entry = new List<byte> { 0, 0, 0, 0, (byte)names[i].Length };
            entry.AddRange(Encoding.ASCII.GetBytes(names[i]));
            entry.Add(0);
            while (i < names.Length - 1 && entry.Count % 4 != 0) entry.Add(0);
            if (i < names.Length - 1) BitConverter.GetBytes(entry.Count).CopyTo(entry.ToArray(), 0);
            var e = entry.ToArray();
            if (i < names.Length - 1) BitConverter.GetBytes(e.Length).CopyTo(e, 0);
            list.AddRange(e);
        }
        var data = new byte[4096];
        var at = Marshal.AllocHGlobal(list.Count);
        Marshal.Copy(list.ToArray(), 0, at, list.Count);
        uint result;
        using (var file = Open(path))
            result = NtQueryEaFile(file, new long[2], data, data.Length, false, at, list.Count, IntPtr.Zero, true);
        Marshal.FreeHGlobal(at);
        var text = "0x" + result.ToString("X8");
        if (result != 0) return text;
        for (int i = 0; ; ) {
            text += " " + Encoding.ASCII.GetString(data, i + 8, data[i + 5]) + "=" + BitConverter.ToUInt16(data, i + 6);
            int next = BitConverter.ToInt32(data, i);
            if (next == 0) return text;
            i += next;
        }
    }

    public static string ShortNames(string path) {
        bool enabled;
        using (var file = Open(path))
            return AreShortNamesEnabled(file, out enabled) ? enabled.ToString() : "error " + Marshal.GetLastWin32Error();
    }

    // Code integrity checks the file's signature and keeps the result in $KERNEL.PURGE.ESBCACHE.
    // Right after a copy the antivirus may hold the file, so this tries again for a while.
    public static string Sign(string path) {
        int error = 0;
        for (int i = 0; i < 60; i++) {
            using (var file = CreateFileW(path, 0x120089, 1, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
                if (!file.IsInvalid && SetCachedSigningLevel(new IntPtr[] { file.DangerousGetHandle() }, 1, 4, file)) return "signed";
                error = Marshal.GetLastWin32Error();
            }
            Thread.Sleep(1000);
        }
        return "error " + error;
    }

    public static string Level(string path) {
        using (var file = Open(path)) {
            uint flags, level, algorithm, size = 64;
            return GetCachedSigningLevel(file, out flags, out level, new byte[64], ref size, out algorithm) ? "level " + level : "none";
        }
    }

    static byte[] Ask(SafeFileHandle file, uint code, byte[] input, int outputSize) {
        var output = new byte[outputSize];
        int got;
        if (!DeviceIoControl(file, code, input, input == null ? 0 : input.Length, outputSize == 0 ? null : output, outputSize, out got, IntPtr.Zero))
            throw new IOException("request " + code.ToString("X") + ": error " + Marshal.GetLastWin32Error());
        Array.Resize(ref output, got);
        return output;
    }

    // FSCTL_QUERY_USN_JOURNAL: size, journal ID, first and next number.
    public static string Journal(string path) {
        using (var file = Open(path)) {
            var j = Ask(file, 0x900F4, null, 80);
            return j.Length + " " + BitConverter.ToUInt64(j, 0).ToString("X") + " " + BitConverter.ToInt64(j, 8) + " " + BitConverter.ToInt64(j, 16);
        }
    }

    // FSCTL_READ_FILE_USN_DATA, as version 2: the file's number.
    public static long Number(string path) {
        using (var file = Open(path))
            return BitConverter.ToInt64(Ask(file, 0x900EB, null, 1024), 24);
    }

    // The record of version 2 or 3: version, file ID, name.
    public static string Record(string path, ushort version) {
        using (var file = Open(path)) {
            var input = new byte[4];
            BitConverter.GetBytes((ushort)2).CopyTo(input, 0);
            BitConverter.GetBytes(version).CopyTo(input, 2);
            var r = Ask(file, 0x900EB, input, 1024);
            int v = BitConverter.ToUInt16(r, 4), extra = v == 3 ? 16 : 0;
            int length = BitConverter.ToUInt16(r, 56 + extra), offset = BitConverter.ToUInt16(r, 58 + extra);
            return v + " " + BitConverter.ToUInt64(r, 8).ToString("X") + " " + Encoding.Unicode.GetString(r, offset, length);
        }
    }

    public static long Close(string path) {
        using (var file = Open(path))
            return BitConverter.ToInt64(Ask(file, 0x900EF, null, 8), 0);
    }

    public static string FileId(string path) {
        var info = new byte[52];
        using (var file = Open(path)) {
            if (!GetFileInformationByHandle(file, info)) throw new IOException("error " + Marshal.GetLastWin32Error());
            return ((ulong)BitConverter.ToUInt32(info, 44) << 32 | BitConverter.ToUInt32(info, 48)).ToString("X");
        }
    }
    [DllImport("kernel32", SetLastError = true)] static extern bool GetFileInformationByHandle(SafeFileHandle file, byte[] info);
    [DllImport("ntdll")] static extern uint NtFsControlFile(SafeFileHandle file, IntPtr evt, IntPtr apc, IntPtr context, long[] status,
        uint code, byte[] input, int inputSize, IntPtr output, int outputSize);

    // The requests of btrfs are of an unknown device type, so DeviceIoControl would send them as device requests.
    static uint Btrfs(SafeFileHandle file, uint code, byte[] input) {
        return NtFsControlFile(file, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new long[2], code, input, input.Length, IntPtr.Zero, 0);
    }

    // Our own request FSCTL_BTRFS_SET_XATTR, which Linux tools use through the shell extension.
    public static string SetXattr(string path, string name, byte[] value) {
        var input = new List<byte>();
        input.AddRange(BitConverter.GetBytes((ushort)name.Length));
        input.AddRange(BitConverter.GetBytes((ushort)value.Length));
        input.AddRange(Encoding.ASCII.GetBytes(name));
        input.AddRange(value);
        using (var file = Open(path, 0x12019F))
            return "0x" + Btrfs(file, 0x22210D, input.ToArray()).ToString("X8");
    }

    public static byte[] UserList(string own, string kernel) { return List2(own, kernel); }

    // FSCTL_BTRFS_CREATE_SUBVOL and FSCTL_BTRFS_CREATE_SNAPSHOT, asked on the folder that gets the new one.
    public static void Subvolume(string folder, string name) {
        var input = new List<byte>();
        input.AddRange(new byte[8]);
        input.AddRange(BitConverter.GetBytes((ushort)(name.Length * 2)));
        input.AddRange(Encoding.Unicode.GetBytes(name));
        using (var dir = Open(folder, 0x120116 | 0x100000)) {
            uint result = Btrfs(dir, 0x2220A9, input.ToArray());
            if (result != 0) throw new IOException("new subvolume: 0x" + result.ToString("X8"));
        }
    }

    public static void Snapshot(string source, string folder, string name) {
        using (var subvol = Open(source, 0x1200A9))
        using (var dir = Open(folder, 0x120116 | 0x100000)) {
            var input = new List<byte>();
            input.AddRange(BitConverter.GetBytes(subvol.DangerousGetHandle().ToInt64()));
            input.AddRange(new byte[8]);
            input.AddRange(BitConverter.GetBytes((ushort)(name.Length * 2)));
            input.AddRange(Encoding.Unicode.GetBytes(name));
            uint result = Btrfs(dir, 0x2220AD, input.ToArray());
            if (result != 0) throw new IOException("snapshot: 0x" + result.ToString("X8"));
        }
    }

    // A handle that writes while others read the file.
    public static FileStream Writer(string path) {
        return new FileStream(path, FileMode.Open, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
    }

    // FSCTL_DUPLICATE_EXTENTS_TO_FILE: the first 4 KB of source become the first 4 KB of target, without a copy.
    public static void Clone(string source, string target) {
        using (var from = Open(source))
        using (var to = Open(target, 0xC0000000)) {
            var input = new byte[32];
            BitConverter.GetBytes(from.DangerousGetHandle().ToInt64()).CopyTo(input, 0);
            BitConverter.GetBytes(4096L).CopyTo(input, 24);
            Ask(to, 0x98344, input, 0);
        }
    }

    // FSCTL_BTRFS_SET_INODE_INFO with the NODATACOW flag, as chattr +C: the file's data is then written in place.
    public static void NoCow(string path) {
        var input = new byte[48];
        BitConverter.GetBytes(2L).CopyTo(input, 0);
        BitConverter.GetBytes(1).CopyTo(input, 8);
        using (var file = Open(path, 0x120196)) {
            uint result = Btrfs(file, 0x2220B5, input);
            if (result != 0) throw new IOException("nodatacow: 0x" + result.ToString("X8"));
        }
    }

    // A change that NTFS answers by dropping the purge marks, or not.
    public static void Change(string change, string f) {
        switch (change) {
            case "read": File.ReadAllBytes(f); break;
            case "append": using (var s = new FileStream(f, FileMode.Append)) s.WriteByte(1); break;
            case "same byte": { var b = File.ReadAllBytes(f); using (var s = new FileStream(f, FileMode.Open)) s.WriteByte(b[0]); } break;
            case "grow": using (var s = new FileStream(f, FileMode.Open)) s.SetLength(s.Length + 4096); break;
            case "shrink": using (var s = new FileStream(f, FileMode.Open)) s.SetLength(s.Length - 1); break;
            case "same size": using (var s = new FileStream(f, FileMode.Open)) s.SetLength(s.Length); break;
            case "mapped":
                using (var m = MemoryMappedFile.CreateFromFile(f, FileMode.Open))
                using (var v = m.CreateViewAccessor(0, 16)) { v.Write(0, (byte)(v.ReadByte(0) ^ 1)); v.Flush(); }
                break;
            case "overwrite": using (Open(f, 0x40000000, 5)) { } break;
            case "zero": { var z = new byte[16]; BitConverter.GetBytes(16L).CopyTo(z, 8); using (var h = Open(f, 0xC0000000)) Ask(h, 0x980C8, z, 0); } break;
            case "sparse": using (var h = Open(f, 0xC0000000)) Ask(h, 0x900C4, null, 0); break;
            case "reparse": using (var h = Open(f, 0xC0000000)) Ask(h, 0x900A4, Reparse(), 0); break;
            case "stream": using (var h = Open(f + ":s", 0x40000000, 4)) using (var s = new FileStream(h, FileAccess.Write)) s.WriteByte(1); break;
            case "rename": File.Move(f, f + ".r"); File.Move(f + ".r", f); break;
            case "hard link": if (!CreateHardLinkW(f + ".l", f, IntPtr.Zero)) throw new IOException("link: error " + Marshal.GetLastWin32Error()); break;
            case "attributes": File.SetAttributes(f, FileAttributes.Hidden); File.SetAttributes(f, FileAttributes.Archive); break;
            case "times": File.SetLastWriteTime(f, new DateTime(2020, 1, 1)); break;
            case "security": File.SetAccessControl(f, File.GetAccessControl(f)); break;
            case "own mark": Set(f, "WOB.OWN", 1); break;
            case "transaction":
            case "cancelled transaction": {
                var t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, null);
                using (var h = CreateFileTransactedW(f, 0xC0000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero)) {
                    if (h.IsInvalid) throw new IOException("transacted open: error " + Marshal.GetLastWin32Error());
                    using (var s = new FileStream(h, FileAccess.ReadWrite)) { s.Seek(0, SeekOrigin.End); s.WriteByte(1); }
                }
                if (change == "transaction") CommitTransaction(t); else RollbackTransaction(t);
                CloseHandle(t);
            } break;
            default: throw new ArgumentException(change);
        }
    }

    // An app execution alias tag with no data, which any file may take.
    static byte[] Reparse() {
        var r = new byte[12];
        BitConverter.GetBytes(0x8000001Bu).CopyTo(r, 0);
        BitConverter.GetBytes((ushort)4).CopyTo(r, 4);
        return r;
    }
}
