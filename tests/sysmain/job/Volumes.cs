using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

// Lists volumes the way sysmain.dll does (PfDiRetrieveVolumes, PfDiVolumeAdd, PfDiGetVolumeInfo), then looks for the
// system volume as DvcInfoIsSystemVolume does. SysMain stops with error 1168 when it is missing.
public static class Volumes {
    [StructLayout(LayoutKind.Sequential)] struct SP_DEVICE_INTERFACE_DATA { public int cbSize; public Guid g; public int Flags; public IntPtr Reserved; }
    [StructLayout(LayoutKind.Sequential)] struct IO_STATUS_BLOCK { public IntPtr Status; public IntPtr Info; }
    [StructLayout(LayoutKind.Sequential)] struct UNICODE_STRING { public ushort Length, MaximumLength; public IntPtr Buffer; }
    [StructLayout(LayoutKind.Sequential)] struct OBJECT_ATTRIBUTES { public int Length; public IntPtr Root; public IntPtr Name; public uint Attributes; public IntPtr Sd, Sqos; }

    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr SetupDiGetClassDevsW(ref Guid g, IntPtr e, IntPtr w, int f);
    [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiEnumDeviceInterfaces(IntPtr s, IntPtr d, ref Guid g, int i, ref SP_DEVICE_INTERFACE_DATA data);
    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool SetupDiGetDeviceInterfaceDetailW(IntPtr s, ref SP_DEVICE_INTERFACE_DATA data, IntPtr detail, int size, out int need, IntPtr dev);
    [DllImport("setupapi.dll")] static extern bool SetupDiDestroyDeviceInfoList(IntPtr s);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFileW(string n, uint a, uint s, IntPtr sa, uint c, uint f, IntPtr t);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern uint GetSystemWindowsDirectoryW(StringBuilder b, uint n);
    [DllImport("ntdll.dll")] static extern int NtQueryVolumeInformationFile(IntPtr h, out IO_STATUS_BLOCK io, IntPtr buf, int len, int cls);
    [DllImport("ntdll.dll")] static extern int NtQueryObject(IntPtr h, int cls, IntPtr buf, int len, out int ret);
    [DllImport("ntdll.dll")] static extern int NtCreateFile(out IntPtr h, uint access, ref OBJECT_ATTRIBUTES oa, out IO_STATUS_BLOCK io, IntPtr size, uint attr, uint share, uint disp, uint opts, IntPtr ea, uint ealen);

    public static readonly Guid Volume = new Guid("53f5630d-b6bf-11d0-94f2-00a0c91efb8b");
    public static readonly Guid Hidden = new Guid("7f108a28-9833-4b3b-b780-2c6b5fa5c062");

    public static List<string> Interfaces(Guid g, int flags = 0x12) {
        var list = new List<string>();
        IntPtr set = SetupDiGetClassDevsW(ref g, IntPtr.Zero, IntPtr.Zero, flags);
        for (int i = 0; ; i++) {
            var d = new SP_DEVICE_INTERFACE_DATA(); d.cbSize = Marshal.SizeOf(d);
            if (!SetupDiEnumDeviceInterfaces(set, IntPtr.Zero, ref g, i, ref d)) break;
            int need; SetupDiGetDeviceInterfaceDetailW(set, ref d, IntPtr.Zero, 0, out need, IntPtr.Zero);
            IntPtr buf = Marshal.AllocHGlobal(need);
            Marshal.WriteInt32(buf, 8);
            if (SetupDiGetDeviceInterfaceDetailW(set, ref d, buf, need, out need, IntPtr.Zero)) list.Add(Marshal.PtrToStringUni(buf + 4));
            Marshal.FreeHGlobal(buf);
        }
        SetupDiDestroyDeviceInfoList(set);
        return list;
    }

    static string ObjectName(IntPtr h, out int status) {
        IntPtr buf = Marshal.AllocHGlobal(0x1000); int ret;
        status = NtQueryObject(h, 1, buf, 0xffe, out ret);
        string s = status >= 0 ? Marshal.PtrToStringUni(Marshal.ReadIntPtr(buf + 8), Marshal.ReadInt16(buf) / 2) : null;
        Marshal.FreeHGlobal(buf);
        return s;
    }

    // One volume as PfDiVolumeAdd sees it. Returns its name in the list, or null when sysmain leaves it out.
    static string Add(string path, StringBuilder log) {
        IntPtr h = CreateFileW(path, 0, 7, IntPtr.Zero, 3, 0x80, IntPtr.Zero);
        if (h == new IntPtr(-1)) { log.AppendFormat("  open {0} error {1}\n", path, Marshal.GetLastWin32Error()); return null; }
        try {
            IO_STATUS_BLOCK io; IntPtr buf = Marshal.AllocHGlobal(64);
            int st = NtQueryVolumeInformationFile(h, out io, buf, 8, 4);
            int type = Marshal.ReadInt32(buf), chars = Marshal.ReadInt32(buf + 4);
            Marshal.FreeHGlobal(buf);
            if (st < 0) { log.AppendFormat("  devinfo {0} status {1:x}\n", path, st); return null; }
            if (type != 7 && type != 8) return null;
            if ((chars & 0x10) != 0) return null;
            if ((chars & 0x20) == 0) { log.AppendFormat("  NOT MOUNTED {0} chars {1:x}\n", path, chars); return path; }
            int s1; string name = ObjectName(h, out s1);
            if (name == null) { log.AppendFormat("  objname {0} status {1:x}\n", path, s1); return null; }
            var us = new UNICODE_STRING(); us.Length = (ushort)(name.Length * 2); us.MaximumLength = us.Length; us.Buffer = Marshal.StringToHGlobalUni(name);
            IntPtr pus = Marshal.AllocHGlobal(Marshal.SizeOf(us)); Marshal.StructureToPtr(us, pus, false);
            var oa = new OBJECT_ATTRIBUTES(); oa.Length = Marshal.SizeOf(oa); oa.Name = pus; oa.Attributes = 0x40;
            IntPtr v; int st2 = NtCreateFile(out v, 0x100180, ref oa, out io, IntPtr.Zero, 0, 7, 1, 0x20, IntPtr.Zero, 0);
            Marshal.FreeHGlobal(us.Buffer); Marshal.FreeHGlobal(pus);
            if (st2 < 0) { log.AppendFormat("  create {0} ({1}) status {2:x}\n", name, path, st2); return null; }
            buf = Marshal.AllocHGlobal(64);
            int st3 = NtQueryVolumeInformationFile(v, out io, buf, 0x18, 1);
            Marshal.FreeHGlobal(buf); CloseHandle(v);
            if (((uint)st3 & 0xC0000000) == 0xC0000000) { log.AppendFormat("  volinfo {0} status {1:x}\n", name, st3); return null; }
            return name;
        } finally { CloseHandle(h); }
    }

    public static string SystemVolumeName() {
        var b = new StringBuilder(300); GetSystemWindowsDirectoryW(b, 300);
        IntPtr h = CreateFileW("\\\\.\\" + b.ToString().Substring(0, 2), 0, 7, IntPtr.Zero, 3, 0x80, IntPtr.Zero);
        if (h == new IntPtr(-1)) return "open error " + Marshal.GetLastWin32Error();
        int st; string n = ObjectName(h, out st); CloseHandle(h);
        return n ?? ("objname status " + st.ToString("x"));
    }

    // Empty when SysMain would find the system volume. Otherwise what went wrong, and with verbose, every volume.
    public static string Report(bool verbose) {
        var log = new StringBuilder();
        string sys = SystemVolumeName();
        bool found = false;
        foreach (var g in new[] { Hidden, Volume })
            foreach (var p in Interfaces(g)) {
                string n = Add(p, log);
                if (verbose) log.AppendFormat("  {0} {1} => {2}\n", g == Hidden ? "hidden" : "volume", p, n ?? "(left out)");
                if (n != null && string.Equals(n, sys, StringComparison.OrdinalIgnoreCase)) found = true;
            }
        if (!found) log.Insert(0, "SYSTEM VOLUME NOT FOUND: " + sys + "\n");
        return (found && !verbose) ? "" : log.ToString();
    }
}
