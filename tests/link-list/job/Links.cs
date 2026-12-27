using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

// Reads the hidden list of links that NTFS keeps for a whole volume, and opens each one by its number.
public static class Links {
    [StructLayout(LayoutKind.Sequential)] struct US { public ushort Length, Max; public IntPtr Buffer; }
    [StructLayout(LayoutKind.Sequential)] struct OA { public int Length; public IntPtr Root; public IntPtr Name; public int Attributes; public IntPtr SD, QoS; }
    [StructLayout(LayoutKind.Sequential)] struct IOSB { public IntPtr Status, Information; }
    [DllImport("ntdll.dll")] static extern int NtOpenFile(out IntPtr h, uint access, ref OA oa, out IOSB io, uint share, uint options);
    [DllImport("ntdll.dll")] static extern int NtClose(IntPtr h);
    [DllImport("ntdll.dll")] static extern int NtQueryDirectoryFile(IntPtr h, IntPtr e, IntPtr a, IntPtr c, out IOSB io, byte[] buffer, int length, int cls, bool single, IntPtr name, bool restart);
    [DllImport("ntdll.dll")] static extern int NtFsControlFile(IntPtr h, IntPtr e, IntPtr a, IntPtr c, out IOSB io, uint code, IntPtr i, int il, byte[] o, int ol);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern uint GetFinalPathNameByHandle(IntPtr h, System.Text.StringBuilder s, uint n, uint flags);

    static int Open(IntPtr root, byte[] name, uint access, uint options, out IntPtr h) {
        var b = Marshal.AllocHGlobal(name.Length + 2); Marshal.Copy(name, 0, b, name.Length);
        var us = new US { Length = (ushort)name.Length, Max = (ushort)name.Length, Buffer = b };
        var u = Marshal.AllocHGlobal(Marshal.SizeOf(us)); Marshal.StructureToPtr(us, u, false);
        var oa = new OA { Length = Marshal.SizeOf(typeof(OA)), Root = root, Name = u, Attributes = 0x40 };
        IOSB io; int s = NtOpenFile(out h, access, ref oa, out io, 3, options | 0x20);
        Marshal.FreeHGlobal(b); Marshal.FreeHGlobal(u); return s;
    }
    static byte[] W(string s) { return System.Text.Encoding.Unicode.GetBytes(s); }
    static void Check(int s, string what) { if (s != 0) throw new Exception(what + ": " + s.ToString("X8")); }

    static List<KeyValuePair<long, uint>> Read(IntPtr dir, uint tag) {
        var r = new List<KeyValuePair<long, uint>>(); var buf = new byte[16]; bool first = true;
        var t = Marshal.AllocHGlobal(4); Marshal.WriteInt32(t, unchecked((int)tag));
        var us = new US { Length = 4, Max = 4, Buffer = t }; var u = Marshal.AllocHGlobal(Marshal.SizeOf(us)); Marshal.StructureToPtr(us, u, false);
        while (true) {
            IOSB io; int s = NtQueryDirectoryFile(dir, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, buf, buf.Length, 33, true, tag != 0 ? u : IntPtr.Zero, first);
            if (s == unchecked((int)0x80000006) || s == unchecked((int)0xC000000F)) return r;
            Check(s, "list"); first = false;
            r.Add(new KeyValuePair<long, uint>(BitConverter.ToInt64(buf, 0), BitConverter.ToUInt32(buf, 8)));
            // NTFS looks the tag up again on each call, so it would give the same link for ever.
            if (tag != 0) return r;
        }
    }

    // Each line: tag, then path.
    public static string[] All(string drive) {
        IntPtr vol, top, dir, f; var lines = new List<string>();
        Check(Open(IntPtr.Zero, W("\\??\\" + drive), 0x100001, 0, out vol), "open the volume");
        Check(Open(IntPtr.Zero, W("\\??\\" + drive + "\\"), 0x100001, 0, out top), "open the top folder");
        Check(Open(top, W("$Extend\\$Reparse:$R:$INDEX_ALLOCATION"), 0x100001, 0, out dir), "open the list");
        var one = Read(dir, 0);
        for (int i = 1; i < one.Count; i++)
            if (one[i].Value < one[i - 1].Value) throw new Exception("not in the order of the tags");
        var links = Read(dir, 0xA000000C); int symlinks = 0;
        foreach (var e in one) if (e.Value == 0xA000000C) symlinks++;
        if (symlinks > 0 && links[0].Value != 0xA000000C) throw new Exception("a tag is not found");
        foreach (var e in one) {
            Check(Open(vol, BitConverter.GetBytes(e.Key), 0x100080, 0x202000, out f), "open number " + e.Key.ToString("X"));
            var name = new System.Text.StringBuilder(2000); GetFinalPathNameByHandle(f, name, 2000, 0);
            var data = new byte[16384]; IOSB io; Check(NtFsControlFile(f, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, 0x900A8, IntPtr.Zero, 0, data, data.Length), "read the link " + name);
            if (BitConverter.ToUInt32(data, 0) != e.Value) throw new Exception("wrong tag for " + name);
            lines.Add(e.Value.ToString("X8") + " " + name.ToString().Replace("\\\\?\\", "")); NtClose(f);
        }
        NtClose(dir); NtClose(top); NtClose(vol); return lines.ToArray();
    }
}
