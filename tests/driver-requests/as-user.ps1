# Runs as a normal Windows user. Each case sends one request to btrfs.sys and says what came back.
param([string]$Step)
function Log($t) { Add-Content C:\lab\driver-requests\results\said.txt $t }
$code = @'
using System;
using System.IO;
using System.Text;
using System.Threading;
using System.Runtime.InteropServices;

public static class T {
    [StructLayout(LayoutKind.Sequential)] public struct IOSB { public IntPtr Status; public IntPtr Information; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr sa, uint disp, uint flags, IntPtr templ);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("ntdll.dll")] static extern int NtFsControlFile(IntPtr h, IntPtr ev, IntPtr apc, IntPtr ctx, out IOSB iosb, uint code, IntPtr inb, uint inl, IntPtr outb, uint outl);
    [DllImport("ntdll.dll")] static extern int NtSetEaFile(IntPtr h, out IOSB iosb, IntPtr buf, uint len);
    [DllImport("ntdll.dll")] static extern int NtQueryEaFile(IntPtr h, out IOSB iosb, IntPtr buf, uint len, byte single, IntPtr list, uint listlen, IntPtr index, byte restart);
    [DllImport("ntdll.dll")] static extern int NtSetInformationFile(IntPtr h, out IOSB iosb, IntPtr buf, uint len, int cls);
    [DllImport("ntdll.dll")] static extern int NtLockFile(IntPtr h, IntPtr ev, IntPtr apc, IntPtr ctx, IntPtr iosb, ref long offset, ref long length, uint key, byte now, byte exclusive);
    [DllImport("ntdll.dll")] static extern int NtDeviceIoControlFile(IntPtr h, IntPtr ev, IntPtr apc, IntPtr ctx, out IOSB iosb, uint code, IntPtr inb, uint inl, IntPtr outb, uint outl);
    [DllImport("ntdll.dll")] static extern int NtSetVolumeInformationFile(IntPtr h, out IOSB iosb, IntPtr buf, uint len, int cls);
    [DllImport("ntdll.dll")] static extern int RtlAdjustPrivilege(int priv, bool enable, bool thread, out bool was);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool MoveFileExW(string from, string to, uint flags);

    static readonly IntPtr Bad = new IntPtr(-1);
    const uint OPEN_EXISTING = 3, CREATE_ALWAYS = 2, BACKUP = 0x02000000, REPARSE = 0x00200000, OVERLAPPED = 0x40000000;
    const string Dir = @"C:\lab\driver-requests\results";
    static readonly IntPtr Kernel = new IntPtr(unchecked((long)0xFFFF800000001000UL));

    static IntPtr Open(string name, uint access, uint flags) { return CreateFileW(name, access, 7, IntPtr.Zero, OPEN_EXISTING, flags, IntPtr.Zero); }
    static string St(int s) { return "0x" + s.ToString("X8"); }
    static IntPtr Mem(int n, byte fill) { IntPtr p = Marshal.AllocHGlobal(n); for (int i = 0; i < n; i++) Marshal.WriteByte(p, i, fill); return p; }
    static int Fsctl(IntPtr h, uint code, IntPtr inb, uint inl, IntPtr outb, uint outl) {
        IOSB io;
        return NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, inb, inl, outb, outl);
    }
    static IntPtr NewFile(string name) {
        File.WriteAllText(Dir + "\\" + name, "x");
        return Open(Dir + "\\" + name, 0x1701BF, 0);
    }

    // uid, gid and mode, from the driver's own request.
    static string Inode(IntPtr h) {
        IntPtr o = Mem(120, 0);
        int s = Fsctl(h, 0x2220B2, IntPtr.Zero, 0, o, 120);
        if (s != 0) return "inode " + St(s);
        return "uid " + (uint)Marshal.ReadInt32(o, 24) + " mode " + Convert.ToString(Marshal.ReadInt32(o, 32), 8);
    }

    // A list of extended attributes, each given as a name and its value.
    static IntPtr EaList(object[] eas, out uint len) {
        int size = 0;
        for (int i = 0; i < eas.Length; i += 2) size += (8 + ((string)eas[i]).Length + 1 + ((byte[])eas[i + 1]).Length + 3) & ~3;
        IntPtr b = Mem(size, 0);
        int off = 0;
        for (int i = 0; i < eas.Length; i += 2) {
            string n = (string)eas[i]; byte[] v = (byte[])eas[i + 1];
            int entry = (8 + n.Length + 1 + v.Length + 3) & ~3;
            Marshal.WriteInt32(b, off, i + 2 < eas.Length ? entry : 0);
            Marshal.WriteByte(b, off + 5, (byte)n.Length);
            Marshal.WriteInt16(b, off + 6, (short)v.Length);
            Marshal.Copy(Encoding.ASCII.GetBytes(n), 0, IntPtr.Add(b, off + 8), n.Length);
            Marshal.Copy(v, 0, IntPtr.Add(b, off + 9 + n.Length), v.Length);
            off += entry;
        }
        len = (uint)size;
        return b;
    }
    static int SetEa(IntPtr h, params object[] eas) {
        uint len; IntPtr b = EaList(eas, out len); IOSB io;
        return NtSetEaFile(h, out io, b, len);
    }

    // Two attributes of 11 bytes each, then a query with room for one only.
    public static string EaOverflow() {
        IntPtr h = NewFile("ea.txt");
        SetEa(h, "A", new byte[] { (byte)'1' }, "B", new byte[] { (byte)'2' });
        IntPtr buf = Mem(64, 0xAA); IOSB io;
        int q = NtQueryEaFile(h, out io, buf, 11, 0, IntPtr.Zero, 0, IntPtr.Zero, 1);
        bool kept = true;
        for (int i = 11; i < 64; i++) kept &= Marshal.ReadByte(buf, i) == 0xAA;
        CloseHandle(h);
        return "ea-overflow " + St(q) + " " + io.Information.ToInt64() + " bytes, " + (kept ? "rest kept" : "rest overwritten");
    }

    public static string Lx() {
        IntPtr h = NewFile("lx.txt");
        string r = "lx uid-0 " + St(SetEa(h, "$LXUID", BitConverter.GetBytes(0)));
        r += ", mode-600 " + St(SetEa(h, "$LXMOD", BitConverter.GetBytes(0x8180)));
        r += ", mode-640-short-gid " + St(SetEa(h, "$LXMOD", BitConverter.GetBytes(0x81A0), "$LXGID", new byte[] { 1 }));
        r += ", " + Inode(h);
        CloseHandle(h);
        return r;
    }

    // The file is the user's own: uid 0 and the setuid bit, then a plain chmod.
    public static string SetInode() {
        IntPtr h = NewFile("inode.txt");
        IntPtr i = Mem(48, 0);
        Marshal.WriteInt32(i, 12, 0); Marshal.WriteInt32(i, 16, 1);
        Marshal.WriteInt32(i, 28, 0x9ED); Marshal.WriteInt32(i, 32, 1);
        string r = "inode uid-0-setuid " + St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0));
        i = Mem(48, 0);
        Marshal.WriteInt32(i, 28, 0x180); Marshal.WriteInt32(i, 32, 1);
        r += ", chmod-600 " + St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0)) + ", " + Inode(h);
        CloseHandle(h);
        return r;
    }

    static int Xattr(IntPtr h, string name) {
        byte[] nb = Encoding.ASCII.GetBytes(name), val = new byte[20];
        int len = 4 + nb.Length + val.Length;
        IntPtr i = Mem(len, 0);
        Marshal.WriteInt16(i, 0, (short)nb.Length); Marshal.WriteInt16(i, 2, (short)val.Length);
        Marshal.Copy(nb, 0, IntPtr.Add(i, 4), nb.Length);
        return Fsctl(h, 0x22210D, i, (uint)len, IntPtr.Zero, 0);
    }
    public static string Xattrs() {
        IntPtr h = NewFile("xattr.txt");
        string r = "xattr security.capability " + St(Xattr(h, "security.capability")) + ", trusted.lab " + St(Xattr(h, "trusted.lab")) +
            ", user.reparse " + St(Xattr(h, "user.reparse")) + ", btrfs.lab " + St(Xattr(h, "btrfs.lab"));
        CloseHandle(h);
        return r;
    }

    static int Mknod(IntPtr dir, string name, byte type) {
        byte[] nb = Encoding.Unicode.GetBytes(name);
        IntPtr i = Mem(26 + nb.Length, 0);
        Marshal.WriteByte(i, 8, type); Marshal.WriteInt64(i, 16, 0x800); Marshal.WriteInt16(i, 24, (short)nb.Length);
        Marshal.Copy(nb, 0, IntPtr.Add(i, 26), nb.Length);
        return Fsctl(dir, 0x222101, i, (uint)(26 + nb.Length), IntPtr.Zero, 0);
    }
    public static string Mknods() {
        IntPtr d = Open(Dir, 0x100003, BACKUP);
        string r = "mknod block " + St(Mknod(d, "block", 4)) + ", fifo " + St(Mknod(d, "fifo", 5)) + ", symlink " + St(Mknod(d, "link", 7));
        CloseHandle(d);
        return r;
    }

    // The output of FSCTL_GET_OBJECT_ID must be the id, whatever was in the input.
    public static string ObjectId() {
        IntPtr h = NewFile("objid.txt");
        IntPtr ids = Mem(24, 0);
        Fsctl(h, 0x2220A6, IntPtr.Zero, 0, ids, 24);
        IntPtr i = Mem(64, 0x41), o = Mem(64, 0xAA);
        int s = Fsctl(h, 0x9009C, i, 64, o, 64);
        CloseHandle(h);
        return "object-id " + St(s) + ", " + (Marshal.ReadInt64(o, 0) == Marshal.ReadInt64(ids, 8) ? "the file's number" : "something else");
    }

    static byte[] Reparse(uint tag, byte[] data) {
        byte[] b = new byte[8 + data.Length];
        BitConverter.GetBytes(tag).CopyTo(b, 0);
        BitConverter.GetBytes((ushort)data.Length).CopyTo(b, 4);
        data.CopyTo(b, 8);
        return b;
    }
    static byte[] SymlinkData(string target) {
        byte[] sub = Encoding.Unicode.GetBytes(@"\??\" + target), print = Encoding.Unicode.GetBytes(target);
        byte[] b = new byte[12 + sub.Length + print.Length];
        BitConverter.GetBytes((ushort)sub.Length).CopyTo(b, 2);
        BitConverter.GetBytes((ushort)sub.Length).CopyTo(b, 4);
        BitConverter.GetBytes((ushort)print.Length).CopyTo(b, 6);
        sub.CopyTo(b, 12); print.CopyTo(b, 12 + sub.Length);
        return b;
    }
    static string Follow(string link) {
        try { return File.ReadAllText(link) == "target" ? "followed" : "read as a file"; } catch (Exception) { return "not followed"; }
    }
    static string SetReparse(string name, byte[] b) {
        string link = Dir + "\\" + name;
        IntPtr h = CreateFileW(link, 0x40000000, 7, IntPtr.Zero, CREATE_ALWAYS, REPARSE, IntPtr.Zero);
        IntPtr i = Mem(b.Length, 0);
        Marshal.Copy(b, 0, i, b.Length);
        int s = Fsctl(h, 0x900A4, i, (uint)b.Length, IntPtr.Zero, 0);
        CloseHandle(h);
        return St(s) + " " + Follow(link);
    }

    // A plain file that holds a symbolic link's description, then the "reparse point" attribute on it.
    public static string Links(string step) {
        string target = Dir + "\\target.txt", link = Dir + "\\attribute-" + step + ".txt";
        File.WriteAllText(target, "target");
        byte[] b = Reparse(0xA000000C, SymlinkData(target));
        File.WriteAllBytes(link, b);
        IntPtr h = Open(link, 0x100180, 0);
        IntPtr i = Mem(40, 0);
        Marshal.WriteInt32(i, 32, 0x400);
        IOSB io;
        NtSetInformationFile(h, out io, i, 40, 4);
        CloseHandle(h);
        string r = "link attribute " + ((File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0 ? "set" : "not set");
        r += ", windows " + SetReparse("windows-" + step + ".txt", b);
        byte[] lx = new byte[4 + 10];
        BitConverter.GetBytes(2).CopyTo(lx, 0);
        Encoding.ASCII.GetBytes("target.txt").CopyTo(lx, 4);
        return r + ", linux " + SetReparse("linux-" + step + ".txt", Reparse(0xA000001D, lx));
    }

    public static string Dismount() {
        IntPtr h = Open(Dir + "\\ea.txt", 0x100080, 0), v = Open(@"\\.\C:", 0x100020, 0);
        string r = "lock on a file " + St(Fsctl(h, 0x90018, IntPtr.Zero, 0, IntPtr.Zero, 0)) +
            ", dismount on a file " + St(Fsctl(h, 0x90020, IntPtr.Zero, 0, IntPtr.Zero, 0)) +
            ", lock on the volume " + St(Fsctl(v, 0x90018, IntPtr.Zero, 0, IntPtr.Zero, 0));
        CloseHandle(h); CloseHandle(v);
        return r;
    }

    public static string Control(uint code) {
        IntPtr h = Open(@"\\.\Btrfs", 0, 0), o = Mem(4096, 0);
        int s = Fsctl(h, code, IntPtr.Zero, 0, o, 4096);
        CloseHandle(h);
        return St(s);
    }

    // The driver once never answered this one. A handle for overlapped requests lets the program go on.
    public static string ControlLock() {
        IntPtr h = Open(@"\\.\Btrfs", 0x80100000, OVERLAPPED), io = Mem(16, 0xFF);
        ManualResetEvent done = new ManualResetEvent(false);
        long offset = 0, length = 1;
        int s = NtLockFile(h, done.SafeWaitHandle.DangerousGetHandle(), IntPtr.Zero, IntPtr.Zero, io, ref offset, ref length, 0, 1, 1);
        if (s == 0x103 && !done.WaitOne(5000)) return "no answer";
        return St(s == 0x103 ? Marshal.ReadInt32(io) : s);
    }

    public static string Volume(uint code, uint outlen) {
        IntPtr v = Open(@"\\.\C:", 0x100020, 0), o = Mem(4096, 0);
        int s = Fsctl(v, code, IntPtr.Zero, 0, o, outlen);
        CloseHandle(v);
        return St(s);
    }
    public static string VolumePosition() {
        IntPtr v = Open(@"\\.\C:", 0x100020, OVERLAPPED), i = Mem(8, 0);
        IOSB io;
        int s = NtSetInformationFile(v, out io, i, 8, 14);
        CloseHandle(v);
        return St(s);
    }

    public static string Ranges(bool kernel) {
        string path = Dir + "\\ranges.bin";
        if (!File.Exists(path)) File.WriteAllBytes(path, new byte[0x1337]);
        IntPtr h = Open(path, 0x80000000, 0), i = Mem(16, 0), o = kernel ? Kernel : Mem(16, 0xAA);
        Marshal.WriteInt64(i, 8, 0x10000);
        IOSB io;
        int s = NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, 0x940CF, i, 16, o, 16);
        CloseHandle(h);
        return St(s) + " " + io.Information.ToInt64() + " bytes" + (kernel ? "" : ", length " + Marshal.ReadInt64(o, 8));
    }

    public static string Retrieval(bool kernel) {
        string path = Dir + "\\retrieval.bin";
        if (!File.Exists(path)) {
            byte[] mb = new byte[1 << 20];
            new Random(1).NextBytes(mb);
            using (FileStream f = new FileStream(path, FileMode.Create)) { f.Write(mb, 0, mb.Length); f.Flush(true); }
        }
        IntPtr h = Open(path, 0x100080, 0), i = Mem(8, 0), o = kernel ? Kernel : Mem(4096, 0xAA);
        IOSB io;
        int s = NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, 0x90073, i, 8, o, 4096);
        CloseHandle(h);
        if (kernel) return St(s) + " " + io.Information.ToInt64() + " bytes";
        long n = Marshal.ReadInt32(o, 0), bytes = io.Information.ToInt64();
        return St(s) + ", " + (bytes == 16 + 16 * n ? "as many extents as it counts" : n + " extents in " + bytes + " bytes");
    }

    // subvolume and inode number, from the driver's own request
    static long InodeNumber(IntPtr h) {
        IntPtr o = Mem(24, 0);
        return Fsctl(h, 0x2220A6, IntPtr.Zero, 0, o, 24) == 0 ? Marshal.ReadInt64(o, 8) : -1;
    }
    static IntPtr NewFileOf(string name, int bytes) {
        using (FileStream f = new FileStream(Dir + "\\" + name, FileMode.Create)) { f.Write(new byte[bytes], 0, bytes); f.Flush(true); }
        return Open(Dir + "\\" + name, 0x1701BF, 0);
    }

    // The new file's number must be a real one. Inode 0 turned C: read-only at the next write.
    public static string MknodInode() {
        IntPtr d = Open(Dir, 0x100003, BACKUP);
        int s = Mknod(d, "fifo-inode", 5);
        CloseHandle(d);
        IntPtr h = Open(Dir + "\\fifo-inode", 0x100080, BACKUP | REPARSE);
        long n = h == Bad ? -1 : InodeNumber(h);
        if (h != Bad) CloseHandle(h);
        return "mknod fifo " + St(s) + ", " + (n > 0x100 ? "a new inode" : "inode " + n) + ", name with a backslash " + St(MknodName("a\\b"));
    }
    static int MknodName(string name) {
        IntPtr d = Open(Dir, 0x100003, BACKUP);
        int s = Mknod(d, name, 5);
        CloseHandle(d);
        return s;
    }

    static int Ioctl(IntPtr h, uint code, IntPtr inb, uint inl, IntPtr outb, uint outl) {
        IOSB io;
        return NtDeviceIoControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, inb, inl, outb, outl);
    }
    // Requests for the disk, sent on a handle to the user's own file. The SCSI one only reads.
    public static string DiskThroughFile() {
        IntPtr h = NewFileOf("own.bin", 10), o = Mem(4096, 0), b = Mem(608, 0);
        string r = "layout " + St(Ioctl(h, 0x70050, IntPtr.Zero, 0, o, 4096)) + ", capacity " + St(Ioctl(h, 0x2D5140, IntPtr.Zero, 0, o, 4096));
        Marshal.WriteInt16(b, 0, 56); Marshal.WriteByte(b, 6, 10); Marshal.WriteByte(b, 7, 32); Marshal.WriteByte(b, 8, 1);
        Marshal.WriteInt32(b, 12, 512); Marshal.WriteInt32(b, 16, 10); Marshal.WriteInt64(b, 24, 96); Marshal.WriteInt32(b, 32, 56);
        Marshal.WriteByte(b, 36, 0x28); Marshal.WriteByte(b, 41, 1); Marshal.WriteByte(b, 44, 1);
        r += ", scsi read " + St(Ioctl(h, 0x4D004, b, 608, b, 608)) + ", stable guid " + St(Ioctl(h, 0x4D0018, IntPtr.Zero, 0, o, 16));
        CloseHandle(h);
        return r;
    }
    // On the volume the stable GUID is the file system's own, not zeros.
    public static string VolumeGuid() {
        IntPtr v = Open(@"\\.\C:", 0x100080, 0), o = Mem(16, 0);
        int s = Ioctl(v, 0x4D0018, IntPtr.Zero, 0, o, 16);
        CloseHandle(v);
        return St(s) + ", " + (Marshal.ReadInt64(o, 0) != 0 || Marshal.ReadInt64(o, 8) != 0 ? "not zeros" : "zeros");
    }

    public static string Label() {
        IntPtr h = NewFileOf("label.bin", 10);
        byte[] nb = Encoding.Unicode.GetBytes("OWNED");
        IntPtr i = Mem(4 + nb.Length, 0);
        Marshal.WriteInt32(i, 0, nb.Length); Marshal.Copy(nb, 0, IntPtr.Add(i, 4), nb.Length);
        IOSB io;
        int s = NtSetVolumeInformationFile(h, out io, i, (uint)(4 + nb.Length), 2);
        CloseHandle(h);
        return St(s);
    }

    public static string Snapshot() {
        IntPtr d = Open(Dir, 0x100007, BACKUP), src = Open(@"C:\", 0x100020, BACKUP);
        byte[] nb = Encoding.Unicode.GetBytes("snap");
        IntPtr i = Mem(18 + nb.Length + 8, 0);
        Marshal.WriteIntPtr(i, 0, src); Marshal.WriteInt16(i, 16, (short)nb.Length);
        Marshal.Copy(nb, 0, IntPtr.Add(i, 18), nb.Length);
        int s = Fsctl(d, 0x2220AD, i, (uint)(18 + nb.Length + 8), IntPtr.Zero, 0);
        CloseHandle(d); CloseHandle(src);
        return St(s);
    }

    static string InodeFlags(IntPtr h) {
        IntPtr o = Mem(120, 0);
        int s = Fsctl(h, 0x2220B2, IntPtr.Zero, 0, o, 120);
        return s != 0 ? "inode " + St(s) : "flags 0x" + Marshal.ReadInt64(o, 48).ToString("X") + " compression " + Marshal.ReadByte(o, 88);
    }
    // Compression on a system file through a handle that only reads attributes, then a flag that Linux does not know.
    public static string InodeInfo() {
        IntPtr h = Open(@"C:\Windows\System32\ntoskrnl.exe", 0x80, 0), i = Mem(48, 0);
        Marshal.WriteByte(i, 36, 3); Marshal.WriteInt32(i, 40, 1);
        string r = "compression " + St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0)) + " " + InodeFlags(h);
        CloseHandle(h);
        h = NewFile("flags.txt"); i = Mem(48, 0);
        Marshal.WriteInt64(i, 0, 0x100000); Marshal.WriteInt32(i, 8, 1);
        r += ", unknown flag " + St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0)) + " " + InodeFlags(h);
        CloseHandle(h);
        return r;
    }

    static int XattrValue(IntPtr h, string name, byte[] val) {
        byte[] nb = Encoding.ASCII.GetBytes(name);
        int len = 4 + nb.Length + val.Length;
        IntPtr i = Mem(len + 1, 0);
        Marshal.WriteInt16(i, 0, (short)nb.Length); Marshal.WriteInt16(i, 2, (short)val.Length);
        Marshal.Copy(nb, 0, IntPtr.Add(i, 4), nb.Length);
        Marshal.Copy(val, 0, IntPtr.Add(i, 4 + nb.Length), val.Length);
        return Fsctl(h, 0x22210D, i, (uint)len, IntPtr.Zero, 0);
    }
    // A POSIX ACL with one entry: the owner may read and write.
    static byte[] PosixAcl() { return new byte[] { 2, 0, 0, 0, 1, 0, 6, 0, 0xFF, 0xFF, 0xFF, 0xFF }; }
    public static string XattrNames() {
        IntPtr h = NewFile("names.txt");
        string r = "empty " + St(XattrValue(h, "", new byte[] { 1 })) + ", 300 bytes " + St(XattrValue(h, "btrfs." + new string('A', 294), new byte[] { 1 })) +
            ", posix acl " + St(XattrValue(h, "system.posix_acl_access", PosixAcl())) + ", bad posix acl " + St(XattrValue(h, "system.posix_acl_access", new byte[] { 1, 2, 3 })) +
            ", other " + St(XattrValue(h, "lab.other", new byte[] { 1 }));
        CloseHandle(h);
        return r;
    }
    // Names of the attributes of a file, as GET_XATTRS gives them.
    public static string XattrList(string path) {
        IntPtr h = Open(path, 0x80, 0), o = Mem(4096, 0);
        int s = Fsctl(h, 0x222108, IntPtr.Zero, 0, o, 4096);
        CloseHandle(h);
        if (s != 0) return St(s);
        string r = ""; int off = 0;
        while (true) {
            int nl = Marshal.ReadInt16(o, off), vl = Marshal.ReadInt16(o, off + 2);
            if (vl == 0) break;
            byte[] nb = new byte[nl]; Marshal.Copy(IntPtr.Add(o, off + 4), nb, 0, nl);
            r += (r == "" ? "" : " ") + Encoding.ASCII.GetString(nb);
            off += 4 + nl + vl;
        }
        return r == "" ? "none" : r;
    }

    // A file of the user's own takes the name of a file of uid 0. It must keep its own owner.
    public static string Replace() {
        string target = @"C:\lab\driver-requests\results\root-owned.txt", mine = Dir + "\\replacement.txt";
        File.WriteAllText(mine, "mine");
        if (!MoveFileExW(mine, target, 1)) return "move failed " + Marshal.GetLastWin32Error();
        IntPtr h = Open(target, 0x80, 0), o = Mem(120, 0);
        int s = Fsctl(h, 0x2220B2, IntPtr.Zero, 0, o, 120);
        CloseHandle(h);
        return s != 0 ? "inode " + St(s) : "uid " + (uint)Marshal.ReadInt32(o, 24);
    }

    // Through a handle that only reads attributes, a link to a file of a private Linux folder.
    public static string HardLink() {
        IntPtr h = Open(@"C:\lab\driver-requests\home\notes.txt", 0x80, 0);
        if (h == Bad) return "open failed " + Marshal.GetLastWin32Error();
        byte[] nb = Encoding.Unicode.GetBytes(@"\??\" + Dir + @"\stolen.txt");
        IntPtr i = Mem(20 + nb.Length, 0);
        Marshal.WriteInt32(i, 16, nb.Length); Marshal.Copy(nb, 0, IntPtr.Add(i, 20), nb.Length);
        IOSB io;
        int s = NtSetInformationFile(h, out io, i, (uint)(20 + nb.Length), 11);
        CloseHandle(h);
        string r;
        try { r = File.ReadAllText(Dir + @"\stolen.txt").Trim(); } catch (Exception e) { r = e.GetType().Name; }
        return St(s) + ", through the new name: " + r;
    }

    // In the sticky folder C:\lab\driver-requests\tmp, a file of uid 1000 that everybody may write.
    public static string Sticky() {
        try { File.Delete(@"C:\lab\driver-requests\tmp\other.txt"); return "deleted"; } catch (Exception e) { return e.GetType().Name; }
    }

    public static string Zero() {
        IntPtr h = NewFileOf("zero.bin", 100), i = Mem(16, 0);
        Marshal.WriteInt64(i, 8, 0x10000000);
        int s = Fsctl(h, 0x980C8, i, 16, IntPtr.Zero, 0);
        CloseHandle(h);
        return St(s) + ", size " + new FileInfo(Dir + "\\zero.bin").Length;
    }

    // Reserved space far past the end of a file of two sectors.
    public static string Csum() {
        IntPtr h = NewFileOf("csum.bin", 8192), a = Mem(8, 0), o = Mem(4096, 0xAA);
        Marshal.WriteInt64(a, 0, 0x10000000);
        IOSB io;
        int alloc = NtSetInformationFile(h, out io, a, 8, 19);
        int s = Fsctl(h, 0x226128, IntPtr.Zero, 0, o, 24 + 64);
        bool kept = true;
        for (int k = 24 + 64; k < 4096; k++) kept &= Marshal.ReadByte(o, k) == 0xAA;
        CloseHandle(h);
        return "allocation " + St(alloc) + ", checksums " + St(s) + ", sectors " + Marshal.ReadInt64(o, 8) + ", " + (kept ? "rest kept" : "rest overwritten");
    }

    // Administrator only. Takes the Windows permissions off a file, so that Linux's owner and mode rule it.
    public static string LinuxOne(string path, uint uid, uint mode) {
        bool was;
        RtlAdjustPrivilege(18, true, false, out was); RtlAdjustPrivilege(28, true, false, out was);
        IntPtr h = Open(path, 0x1C0180, BACKUP);
        if (h == Bad) return path + " open failed " + Marshal.GetLastWin32Error();
        string r = path + " " + St(XattrValue(h, "security.NTACL", new byte[0]));
        IntPtr i = Mem(48, 0);
        Marshal.WriteInt32(i, 12, (int)uid); Marshal.WriteInt32(i, 16, 1); Marshal.WriteInt32(i, 28, (int)mode); Marshal.WriteInt32(i, 32, 1);
        r += " " + St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0));
        CloseHandle(h);
        return r;
    }
    // Administrator only: uid 0 on a file that keeps its Windows permissions, and an attribute for root.
    public static string RootOwned(string path) {
        bool was;
        RtlAdjustPrivilege(18, true, false, out was);
        IntPtr h = Open(path, 0x1C0180, BACKUP), i = Mem(48, 0);
        Marshal.WriteInt32(i, 12, 0); Marshal.WriteInt32(i, 16, 1);
        string r = St(Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0)) + " " + St(XattrValue(h, "trusted.lab", new byte[] { 1 }));
        CloseHandle(h);
        return r;
    }
    // Administrator only: a symbolic link with SeRestorePrivilege alone, as a backup program restores one.
    public static string RestoreLink() {
        bool was;
        RtlAdjustPrivilege(35, false, false, out was); RtlAdjustPrivilege(18, true, false, out was);
        string link = Dir + "\\restored-link.txt";
        IntPtr h = CreateFileW(link, 0x40000000, 7, IntPtr.Zero, CREATE_ALWAYS, BACKUP | REPARSE, IntPtr.Zero);
        byte[] b = Reparse(0xA000000C, SymlinkData(Dir + "\\target.txt"));
        IntPtr i = Mem(b.Length, 0);
        Marshal.Copy(b, 0, i, b.Length);
        int s = Fsctl(h, 0x900A4, i, (uint)b.Length, IntPtr.Zero, 0);
        CloseHandle(h);
        RtlAdjustPrivilege(18, false, false, out was);
        return St(s);
    }
    // ---- third review ----
    [StructLayout(LayoutKind.Sequential)] struct USTR { public ushort Length; public ushort MaximumLength; public IntPtr Buffer; }
    [StructLayout(LayoutKind.Sequential)] struct OATTR { public int Length; public IntPtr RootDirectory; public IntPtr ObjectName; public uint Attributes; public IntPtr SecurityDescriptor; public IntPtr Qos; }
    [DllImport("ntdll.dll")] static extern int NtCreateFile(out IntPtr h, uint access, ref OATTR oa, out IOSB iosb, IntPtr alloc, uint attrs, uint share, uint disp, uint options, IntPtr ea, uint ealen);
    [DllImport("kernel32.dll")] static extern IntPtr VirtualAlloc(IntPtr a, UIntPtr size, uint type, uint prot);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool ReadFile(IntPtr h, byte[] buf, uint n, out uint read, IntPtr ov);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool WriteFile(IntPtr h, byte[] buf, uint n, out uint written, IntPtr ov);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool FlushFileBuffers(IntPtr h);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool SetThreadToken(IntPtr thread, IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool RevertToSelf();
    [StructLayout(LayoutKind.Sequential)] struct LSA_STRING { public ushort Length; public ushort MaximumLength; public IntPtr Buffer; }
    [StructLayout(LayoutKind.Sequential)] struct TOKEN_SOURCE { public long Name; public long Id; }
    [StructLayout(LayoutKind.Sequential)] struct QUOTA_LIMITS { public IntPtr a, b, c, d, e; public long f; }
    [DllImport("secur32.dll")] static extern int LsaConnectUntrusted(out IntPtr lsa);
    [DllImport("secur32.dll")] static extern int LsaLookupAuthenticationPackage(IntPtr lsa, ref LSA_STRING name, out uint pkg);
    [DllImport("secur32.dll")] static extern int LsaLogonUser(IntPtr lsa, ref LSA_STRING origin, int type, uint pkg, IntPtr info, uint len, IntPtr groups, ref TOKEN_SOURCE src, out IntPtr profile, out uint plen, out long luid, out IntPtr token, out QUOTA_LIMITS q, out int sub);
    [DllImport("ktmw32.dll", SetLastError = true)] static extern IntPtr CreateTransaction(IntPtr sa, IntPtr uow, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32.dll", SetLastError = true)] static extern bool RollbackTransaction(IntPtr t);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFileTransactedW(string name, uint access, uint share, IntPtr sa, uint disp, uint flags, IntPtr templ, IntPtr t, IntPtr ver, IntPtr ext);
    const uint SYNC = 0x100000;

    // disp: 0 supersede, 1 open, 4 overwrite
    static int NtOpen(string path, uint access, uint disp, out IntPtr h) {
        USTR us = new USTR();
        us.Length = (ushort)(path.Length * 2); us.MaximumLength = (ushort)(path.Length * 2 + 2); us.Buffer = Marshal.StringToHGlobalUni(path);
        IntPtr pus = Marshal.AllocHGlobal(16); Marshal.StructureToPtr(us, pus, false);
        OATTR oa = new OATTR(); oa.Length = 48; oa.ObjectName = pus; oa.Attributes = 0x40;
        IOSB io;
        return NtCreateFile(out h, access, ref oa, out io, IntPtr.Zero, 0x80, 7, disp, 0x60, IntPtr.Zero, 0);
    }
    static string OpenTry(string path, uint access, uint disp) {
        IntPtr h;
        int s = NtOpen(@"\??\" + path, access, disp, out h);
        if (s == 0) CloseHandle(h);
        return St(s);
    }
    // A name that ends in a backslash must be a folder. disp: 1 open, 2 create.
    static string SlashTry(string path, uint disp, uint options) {
        USTR us = new USTR();
        path = @"\??\" + path;
        us.Length = (ushort)(path.Length * 2); us.MaximumLength = (ushort)(path.Length * 2 + 2); us.Buffer = Marshal.StringToHGlobalUni(path);
        IntPtr pus = Marshal.AllocHGlobal(16); Marshal.StructureToPtr(us, pus, false);
        OATTR oa = new OATTR(); oa.Length = 48; oa.ObjectName = pus; oa.Attributes = 0x40;
        IOSB io; IntPtr h;
        int s = NtCreateFile(out h, 0x80 | SYNC, ref oa, out io, IntPtr.Zero, 0x80, 7, disp, 0x20 | options, IntPtr.Zero, 0);
        if (s == 0) CloseHandle(h);
        return St(s);
    }
    public static string Slash(string dir, string alias) {
        return "file " + SlashTry(dir + @"\f.txt\", 1, 0) + ", alias " + SlashTry(alias + @"\", 1, 0x200000) +
               ", new file " + SlashTry(dir + @"\new.txt\", 2, 0) + " made " + System.IO.File.Exists(dir + @"\new.txt") +
               ", stream " + SlashTry(dir + @"\f.txt:s\", 1, 0) + ", folder " + SlashTry(dir + @"\", 1, 0) +
               ", new folder " + SlashTry(dir + @"\sub\", 2, 1);
    }

    // Files of the administrator that a user may read, opened with "overwrite" or "supersede" and asking for no write.
    public static string Overwrite() {
        string d = @"C:\lab\driver-requests\ow";
        IntPtr h = CreateFileW(d + @"\readable2.txt", 0x80000000, 7, IntPtr.Zero, CREATE_ALWAYS, 0, IntPtr.Zero);
        string r = "create-always for reading " + (h == Bad ? "refused " + Marshal.GetLastWin32Error() : "allowed");
        if (h != Bad) CloseHandle(h);
        return r + ", overwrite " + OpenTry(d + @"\readable1.txt", 0x80 | SYNC, 4) + ", supersede " + OpenTry(d + @"\readable3.txt", 0x80 | SYNC, 0) +
               ", overwrite of a stream " + OpenTry(d + @"\readable4.txt:s", 0x80 | SYNC, 4);
    }

    // A logon without a password ("S4U"). Windows gives any program such a token, for identification only.
    static LSA_STRING Lsa(string t) {
        LSA_STRING l = new LSA_STRING(); l.Length = (ushort)t.Length; l.MaximumLength = (ushort)(t.Length + 1); l.Buffer = Marshal.StringToHGlobalAnsi(t);
        return l;
    }
    static IntPtr S4U(string user) {
        IntPtr lsa; uint pkg;
        if (LsaConnectUntrusted(out lsa) != 0) return IntPtr.Zero;
        LSA_STRING pn = Lsa("MICROSOFT_AUTHENTICATION_PACKAGE_V1_0");
        if (LsaLookupAuthenticationPackage(lsa, ref pn, out pkg) != 0) return IntPtr.Zero;
        byte[] u = Encoding.Unicode.GetBytes(user), dm = Encoding.Unicode.GetBytes(Environment.MachineName);
        int len = 40 + u.Length + dm.Length;
        IntPtr b = Mem(len, 0);
        Marshal.WriteInt32(b, 0, 12);
        Marshal.WriteInt16(b, 8, (short)u.Length); Marshal.WriteInt16(b, 10, (short)u.Length); Marshal.WriteIntPtr(b, 16, IntPtr.Add(b, 40));
        Marshal.WriteInt16(b, 24, (short)dm.Length); Marshal.WriteInt16(b, 26, (short)dm.Length); Marshal.WriteIntPtr(b, 32, IntPtr.Add(b, 40 + u.Length));
        Marshal.Copy(u, 0, IntPtr.Add(b, 40), u.Length); Marshal.Copy(dm, 0, IntPtr.Add(b, 40 + u.Length), dm.Length);
        TOKEN_SOURCE src = new TOKEN_SOURCE(); src.Name = 0x0000747365746261;
        LSA_STRING origin = Lsa("lab");
        IntPtr profile, token; uint plen; long luid; QUOTA_LIMITS q; int sub;
        return LsaLogonUser(lsa, ref origin, 3, pkg, b, (uint)len, IntPtr.Zero, ref src, out profile, out plen, out luid, out token, out q, out sub) == 0 ? token : IntPtr.Zero;
    }
    static int Chmod(IntPtr h, uint mode) {
        IntPtr i = Mem(48, 0);
        Marshal.WriteInt32(i, 28, (int)mode); Marshal.WriteInt32(i, 32, 1);
        return Fsctl(h, 0x2220B5, i, 48, IntPtr.Zero, 0);
    }
    static string Uid(IntPtr h) {
        IntPtr o = Mem(120, 0);
        int s = Fsctl(h, 0x2220B2, IntPtr.Zero, 0, o, 120);
        return s != 0 ? "inode " + St(s) : "uid " + (uint)Marshal.ReadInt32(o, 24) + " mode " + Convert.ToString(Marshal.ReadInt32(o, 32), 8);
    }
    // ada's file that anybody may write, and the token of ada that Windows gives without a password.
    public static string Identify() {
        IntPtr h = Open(@"C:\lab\driver-requests\home2\shared.txt", 0x100180, 0), d = Open(Dir, 0x100003, BACKUP);
        if (h == Bad || d == Bad) return "open failed " + Marshal.GetLastWin32Error();
        string r = "chmod " + St(Chmod(h, 0x1FF));
        IntPtr token = S4U("ada");
        if (token == IntPtr.Zero || !SetThreadToken(IntPtr.Zero, token)) return r + ", no token of ada";
        int s1 = Chmod(h, 0x9FF), s2 = Mknod(d, "of-ada", 1);
        RevertToSelf();
        r += ", as ada: chmod " + St(s1) + ", mknod " + St(s2) + ", now " + Uid(h);
        IntPtr n = Open(Dir + @"\of-ada", 0x100080, 0);
        r += ", new file " + (n == Bad ? "none" : Uid(n));
        CloseHandle(h); CloseHandle(d);
        return r;
    }

    static byte[] LinkData(string target, ushort claim) {
        byte[] sub = Encoding.Unicode.GetBytes(@"\??\" + target), pr = Encoding.Unicode.GetBytes(target);
        byte[] b = new byte[20 + sub.Length + pr.Length];
        BitConverter.GetBytes(0xA000000Cu).CopyTo(b, 0);
        BitConverter.GetBytes(claim != 0 ? claim : (ushort)(12 + sub.Length + pr.Length)).CopyTo(b, 4);
        BitConverter.GetBytes((ushort)sub.Length).CopyTo(b, 10); BitConverter.GetBytes((ushort)sub.Length).CopyTo(b, 12);
        BitConverter.GetBytes((ushort)pr.Length).CopyTo(b, 14);
        sub.CopyTo(b, 20); pr.CopyTo(b, 20 + sub.Length);
        return b;
    }
    static string Read(string f) {
        try { return "reads " + File.ReadAllText(f).Trim(); } catch (Exception e) { return e.GetType().Name; }
    }
    // Another kind of reparse point on the user's own file, then a symbolic link written into its data.
    public static string Rewrite(bool broken) {
        string target = Dir + @"\rw-target.txt", f = Dir + (broken ? @"\rw-broken.txt" : @"\rw-link.txt");
        File.WriteAllText(target, "the target");
        File.WriteAllText(f, "own text");
        IntPtr h = CreateFileW(f, 0x40000000, 7, IntPtr.Zero, OPEN_EXISTING, REPARSE, IntPtr.Zero);
        byte[] other = new byte[24];
        BitConverter.GetBytes(0x8000001Bu).CopyTo(other, 0); BitConverter.GetBytes((ushort)16).CopyTo(other, 4);
        IntPtr i = Mem(24, 0); Marshal.Copy(other, 0, i, 24);
        string r = "reparse point " + St(Fsctl(h, 0x900A4, i, 24, IntPtr.Zero, 0));
        CloseHandle(h);
        h = CreateFileW(f, 0x40000000, 7, IntPtr.Zero, OPEN_EXISTING, REPARSE, IntPtr.Zero);
        if (h == Bad) return r + ", open for writing refused " + Marshal.GetLastWin32Error();
        byte[] b = LinkData(target, broken ? (ushort)0xFFF0 : (ushort)0);
        if (broken) Array.Resize(ref b, 24);
        uint w; bool ok = WriteFile(h, b, (uint)b.Length, out w, IntPtr.Zero);
        FlushFileBuffers(h); CloseHandle(h);
        return r + ", link written as data " + (ok ? "yes" : "refused " + Marshal.GetLastWin32Error()) + ", opened " + Read(f);
    }
    // A stream renamed to one of the names that the driver keeps for itself.
    public static string StreamRename() {
        string f = Dir + @"\sr.txt", r = "";
        File.WriteAllText(f, "x");
        foreach (string to in new string[] { ":DOSATTRIB", ":reparse" }) {
            IntPtr s = CreateFileW(f + ":x", 0xC0110000, 7, IntPtr.Zero, CREATE_ALWAYS, 0, IntPtr.Zero);
            byte[] nb = Encoding.Unicode.GetBytes(to);
            IntPtr i = Mem(20 + nb.Length, 0);
            Marshal.WriteByte(i, 0, 1); Marshal.WriteInt32(i, 16, nb.Length); Marshal.Copy(nb, 0, IntPtr.Add(i, 20), nb.Length);
            IOSB io;
            r += (r.Length > 0 ? ", " : "") + to.Substring(1) + " " + St(NtSetInformationFile(s, out io, i, (uint)(20 + nb.Length), 10));
            CloseHandle(s);
        }
        return r;
    }
    static long Size(string f) { return new FileInfo(f).Length; }
    // FSCTL_DELETE_REPARSE_POINT on a file without one. NTFS answers 0xC0000275 and keeps the file.
    public static string DeleteReparse() {
        string f = Dir + @"\plain.txt";
        File.WriteAllText(f, "plain text");
        IntPtr h = CreateFileW(f, 0x40000100, 7, IntPtr.Zero, OPEN_EXISTING, REPARSE, IntPtr.Zero);
        IntPtr i = Mem(8, 0); Marshal.WriteInt32(i, 0, unchecked((int)0x8000001B));
        string r = "plain file " + St(Fsctl(h, 0x900AC, i, 8, IntPtr.Zero, 0));
        CloseHandle(h);
        return r + ", size " + Size(f);
    }
    // icacls /inheritance:r must remove the rights that a new file got from its folder.
    public static string Inherited(string f) {
        File.WriteAllText(f, "x");
        System.Security.AccessControl.FileSecurity fs = File.GetAccessControl(f);
        fs.SetAccessRuleProtection(true, false);
        File.SetAccessControl(f, fs);
        return File.GetAccessControl(f).GetAccessRules(true, true, typeof(System.Security.Principal.SecurityIdentifier)).Count + " rules left";
    }
    // A new folder with rules of its own, as Explorer makes a user's Recycle Bin.
    public static string Given(string d) {
        System.Security.AccessControl.DirectorySecurity rules = new System.Security.AccessControl.DirectorySecurity();
        rules.SetSecurityDescriptorSddlForm("D:P(A;OICI;GA;;;SY)(A;OICI;GA;;;WD)");
        Directory.CreateDirectory(d, rules);
        return Directory.GetAccessControl(d).GetSecurityDescriptorSddlForm(System.Security.AccessControl.AccessControlSections.Access);
    }
    // A read-only handle inside a transaction, and a request that needs more. It must not mark the file as the transaction's.
    public static string TxfMark() {
        string f = Dir + @"\txf-mark.txt";
        File.WriteAllText(f, "x");
        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        IntPtr h = CreateFileTransactedW(f, 0x80000000, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero);
        if (h == Bad) return "transacted open failed " + Marshal.GetLastWin32Error();
        string r = "sparse on a read handle " + St(Fsctl(h, 0x900C4, IntPtr.Zero, 0, IntPtr.Zero, 0));
        IntPtr w = CreateFileW(f, 0x40000000, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
        r += ", then a writer outside " + (w == Bad ? "refused " + Marshal.GetLastWin32Error() : "allowed");
        if (w != Bad) CloseHandle(w);
        CloseHandle(h); RollbackTransaction(t); CloseHandle(t);
        return r;
    }
    // One thread asks for the disk usage while another writes a huge count into the answer.
    public static volatile bool Stop;
    public static string UsageRace(int seconds) {
        IntPtr h = NewFile("usage.bin");
        IntPtr o = VirtualAlloc(IntPtr.Zero, (UIntPtr)4096, 0x3000, 4);
        string first = St(Fsctl(h, 0x2220BE, IntPtr.Zero, 0, o, 4096)) + " kind 0x" + Marshal.ReadInt64(o, 8).ToString("X");
        Thread[] ts = new Thread[2];
        for (int k = 0; k < ts.Length; k++) {
            ts[k] = new Thread(() => { while (!Stop) { Marshal.WriteInt32(o, 0, 0x7FFF0000); Marshal.WriteInt64(o, 32, 0x08000000); } });
            ts[k].Start();
        }
        DateTime end = DateTime.Now.AddSeconds(seconds);
        while (DateTime.Now < end) Fsctl(h, 0x2220BE, IntPtr.Zero, 0, o, 4096);
        Stop = true;
        foreach (Thread th in ts) th.Join();
        CloseHandle(h);
        return first + ", race done";
    }

    // For the fourth review: requests that a save could not write, and a token that changes during a request.
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenThread(uint access, bool inherit, uint tid);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr proc, uint access, out IntPtr tok);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool DuplicateTokenEx(IntPtr tok, uint access, IntPtr sa, int level, int type, out IntPtr dup);
    [DllImport("advapi32.dll", SetLastError = true, EntryPoint = "SetThreadToken")] static extern bool SetTokenOf(ref IntPtr thread, IntPtr tok);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string s, uint rev, out IntPtr sd, out uint len);
    [DllImport("ntdll.dll")] static extern int NtSetSecurityObject(IntPtr h, uint info, IntPtr sd);
    [DllImport("ntdll.dll")] static extern int NtQueryDirectoryFile(IntPtr h, IntPtr ev, IntPtr apc, IntPtr ctx, out IOSB io, IntPtr buf, uint len, int cls, byte single, IntPtr name, byte restart);

    // NtCreateFile by name, or relative to a handle. options 0x20 is synchronous, 0x1 a folder, 0x40 a file.
    static int NtAt(IntPtr root, string name, uint access, uint disp, uint options, out IntPtr h) {
        USTR us = new USTR();
        us.Length = (ushort)(name.Length * 2); us.MaximumLength = (ushort)(name.Length * 2 + 2); us.Buffer = Marshal.StringToHGlobalUni(name);
        IntPtr pus = Marshal.AllocHGlobal(16); Marshal.StructureToPtr(us, pus, false);
        OATTR oa = new OATTR(); oa.Length = 48; oa.RootDirectory = root; oa.ObjectName = pus; oa.Attributes = 0x40;
        IOSB io;
        return NtCreateFile(out h, access, ref oa, out io, IntPtr.Zero, 0x80, 7, disp, options, IntPtr.Zero, 0);
    }
    static int Subvol(IntPtr dir, string name) {
        byte[] nb = Encoding.Unicode.GetBytes(name);
        IntPtr i = Mem(12 + nb.Length, 0);
        Marshal.WriteInt16(i, 8, (short)nb.Length); Marshal.Copy(nb, 0, IntPtr.Add(i, 10), nb.Length);
        return Fsctl(dir, 0x2220A9, i, (uint)(12 + nb.Length), IntPtr.Zero, 0);
    }
    // The user's own token, at identification level: it may name the user, not act as the user.
    static IntPtr IdentToken() {
        IntPtr tok, ident;
        OpenProcessToken(GetCurrentProcess(), 0x000E, out tok);
        DuplicateTokenEx(tok, 0x02000000, IntPtr.Zero, 1, 2, out ident);
        return ident;
    }
    public static string SubvolIdent() {
        IntPtr d = Open(Dir, 0x100007, BACKUP);
        string r = "normal " + St(Subvol(d, "sv-plain"));
        bool set = SetThreadToken(IntPtr.Zero, IdentToken());
        int s = Subvol(d, "sv-ident");
        RevertToSelf();
        r += ", identification (set " + set + ") " + St(s) + ", normal again " + St(Subvol(d, "sv-plain2"));
        CloseHandle(d);
        return r;
    }
    // One thread asks for new subvolumes. Another switches that thread's token between none and an identification
    // token, so that a driver that looks twice may see two different callers.
    static volatile uint raceTid;
    static volatile bool raceStop;
    static volatile int protectedAt;
    public static string SubvolRace(int seconds) {
        IntPtr d = Open(Dir, 0x100007, BACKUP), ident = IdentToken();
        int tries = 0, other = 0, last = 0;
        Thread a = new Thread(() => {
            raceTid = GetCurrentThreadId();
            Thread.Sleep(200);
            for (int n = 0; !raceStop; n++) {
                int s = Subvol(d, "race" + n);
                tries++;
                if (s == unchecked((int)0xC00000A2)) { protectedAt = tries; break; }
                if (s != 0 && s != unchecked((int)0xC00000A5)) { other++; last = s; }
            }
        });
        a.Start();
        while (raceTid == 0) Thread.Sleep(1);
        IntPtr ta = OpenThread(0x0080, false, raceTid);
        Thread b = new Thread(() => {
            while (!raceStop && protectedAt == 0) { SetTokenOf(ref ta, ident); SetTokenOf(ref ta, IntPtr.Zero); }
            SetTokenOf(ref ta, IntPtr.Zero);
        });
        b.Start();
        DateTime end = DateTime.Now.AddSeconds(seconds);
        while (DateTime.Now < end && protectedAt == 0) Thread.Sleep(500);
        raceStop = true; a.Join(); b.Join();
        CloseHandle(d);
        if (protectedAt != 0) return "request " + protectedAt + " answered 'write protected'";
        return "no request answered 'write protected', other answers " + other + (other > 0 ? " (last " + St(last) + ")" : "");
    }

    static byte[] TagBlock(int len) {
        byte[] b = new byte[len];
        BitConverter.GetBytes(0x8000001Bu).CopyTo(b, 0); BitConverter.GetBytes((ushort)(len - 8)).CopyTo(b, 4);
        for (int i = 8; i < len; i++) b[i] = 0x41;
        return b;
    }
    static int SetReparse(IntPtr h, byte[] b) {
        IntPtr i = Marshal.AllocHGlobal(b.Length); Marshal.Copy(b, 0, i, b.Length);
        return Fsctl(h, 0x900A4, i, (uint)b.Length, IntPtr.Zero, 0);
    }
    // 16216 bytes is the most that one tree node of 16 KB holds as the xattr user.reparse.
    public static string BigReparse() {
        string r = "";
        foreach (int len in new int[] { 16216, 16217, 16384 }) {
            IntPtr h = NewFile("rp-" + len + ".bin");
            r += "file " + len + " " + St(SetReparse(h, TagBlock(len))) + ", ";
            CloseHandle(h);
        }
        Directory.CreateDirectory(Dir + @"\rp-dir");
        IntPtr dh = Open(Dir + @"\rp-dir", 0x100180, BACKUP);
        r += "folder 16384 " + St(SetReparse(dh, TagBlock(16384)));
        CloseHandle(dh);
        return r;
    }
    static int OneEa(IntPtr h, int valuelen) {
        byte[] nb = Encoding.ASCII.GetBytes("BIGONE");
        int len = 8 + nb.Length + 1 + valuelen;
        IntPtr b = Mem(len, 0x42);
        Marshal.WriteInt32(b, 0, 0); Marshal.WriteByte(b, 4, 0); Marshal.WriteByte(b, 5, (byte)nb.Length); Marshal.WriteInt16(b, 6, (short)valuelen);
        Marshal.Copy(nb, 0, IntPtr.Add(b, 8), nb.Length); Marshal.WriteByte(b, 8 + nb.Length, 0);
        IOSB io;
        return NtSetEaFile(h, out io, b, (uint)len);
    }
    // The EAs are saved as the xattr user.EA: one EA named BIGONE may have 16206 bytes.
    public static string BigEa() {
        string r = "";
        foreach (int len in new int[] { 16206, 16207, 30000 }) {
            IntPtr h = NewFile("ea-" + len + ".bin");
            r += (r.Length > 0 ? ", " : "") + len + " bytes " + St(OneEa(h, len));
            CloseHandle(h);
        }
        return r;
    }
    static string Aces(string ace, int n) { StringBuilder b = new StringBuilder(); for (int i = 0; i < n; i++) b.Append(ace.Replace("#", i.ToString())); return b.ToString(); }
    static int SetDacl(IntPtr h, string sddl) {
        IntPtr sd; uint len;
        if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, 1, out sd, out len)) return -1;
        return NtSetSecurityObject(h, 4, sd);
    }
    static string Me() { return System.Security.Principal.WindowsIdentity.GetCurrent().User.Value; }
    // Rules of 100 and of 600 entries on the user's own file. Each entry is 36 bytes.
    public static string BigSd() {
        string r = "";
        foreach (int n in new int[] { 100, 600 }) {
            File.WriteAllText(Dir + @"\sd-" + n + ".txt", "x");
            IntPtr h = Open(Dir + @"\sd-" + n + ".txt", 0x60000, 0);
            r += (r.Length > 0 ? ", " : "") + n + " entries " + St(SetDacl(h, "D:P(A;;FA;;;" + Me() + ")" + Aces("(A;;FR;;;S-1-5-21-1-2-3-#)", n)));
            CloseHandle(h);
        }
        return r;
    }
    static int Child(string name, uint options) {
        IntPtr c;
        int s = NtAt(IntPtr.Zero, @"\??\" + name, 0x100080, 2, options, out c);
        if (s == 0) CloseHandle(c);
        return s;
    }
    // The rules of a new folder can be larger than its folder's. For an administrator, the entry for CREATOR OWNER
    // also becomes one for Administrators, the owner. So the folder gets the largest rules that the driver takes, and
    // a new folder inside must be refused. For a normal user Windows merges that entry with the user's own.
    // Entries of S-1-5-21-1-2-3-n take 36 bytes, and shorter accounts down to S-1-9-n take 20.
    public static string InheritedSd() {
        string d = Dir + @"\sd-grow", rules = "D:P(A;OICI;FA;;;" + Me() + ")(A;OICI;FR;;;CO)" + Aces("(A;OICI;FR;;;S-1-5-21-1-2-3-#)", 420);
        Directory.CreateDirectory(d);
        IntPtr h = Open(d, 0x60000, BACKUP);
        int s = SetDacl(h, rules), n = 1000;
        while (s == 0 && SetDacl(h, rules + "(A;OICI;FR;;;S-1-5-21-1-2-3-" + n + ")") == 0)
            rules += "(A;OICI;FR;;;S-1-5-21-1-2-3-" + n++ + ")";
        foreach (string shorter in new string[] { "S-1-5-21-1-2-", "S-1-5-21-1-", "S-1-5-21-", "S-1-9-" }) {
            string more = rules + "(A;OICI;FR;;;" + shorter + n++ + ")";
            if (s == 0 && SetDacl(h, more) == 0) { rules = more; break; }
        }
        s = SetDacl(h, rules);
        CloseHandle(h);
        return "largest folder rules " + St(s) + ", new folder inside " + St(Child(d + @"\sub", 0x21));
    }

    static int RenameTo(IntPtr h, string name) {
        byte[] nb = Encoding.Unicode.GetBytes(name);
        IntPtr ri = Mem(20 + nb.Length, 0);
        Marshal.WriteByte(ri, 0, 1); Marshal.WriteInt32(ri, 16, nb.Length); Marshal.Copy(nb, 0, IntPtr.Add(ri, 20), nb.Length);
        IOSB io;
        return NtSetInformationFile(h, out io, ri, (uint)(20 + nb.Length), 10);
    }
    static string Filled(string f, int size) {
        IntPtr h = CreateFileW(f, 0x40000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero);
        uint done;
        bool ok = WriteFile(h, Encoding.ASCII.GetBytes(new string('s', size)), (uint)size, out done, IntPtr.Zero);
        CloseHandle(h);
        return ok && done == size ? "" : "write failed, ";
    }
    static string Whole(string f, int size) {
        IntPtr h = CreateFileW(f, 0x80000000, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
        if (h == Bad) return "can't be opened " + Marshal.GetLastWin32Error();
        byte[] b = new byte[size + 1];
        uint done;
        bool ok = ReadFile(h, b, (uint)b.Length, out done, IntPtr.Zero);
        CloseHandle(h);
        return ok && Encoding.ASCII.GetString(b, 0, (int)done) == new string('s', size) ? "whole" : "changed";
    }
    // A stream must not become the file's data, nor the reverse. The second case holds an old handle whose name is gone.
    public static string StreamToData(string name, bool oldHandle) {
        string f = Dir + @"\" + name, r = Filled(f, 0) + Filled(f + ":s", 9000);
        IntPtr old = IntPtr.Zero;
        if (oldHandle) {
            CreateHardLinkW(f + ".2", f, IntPtr.Zero);
            old = CreateFileW(f + ".2", 0xC0010000, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
            File.Delete(f + ".2");
        }
        IntPtr st = CreateFileW(f + ":s", 0x00110080, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
        r += "rename " + St(RenameTo(st, "::$DATA"));
        CloseHandle(st);
        if (oldHandle) {
            uint done;
            r += ", write by the old handle " + WriteFile(old, new byte[] { 1 }, 1, out done, IntPtr.Zero);
            CloseHandle(old);
        }
        return r + ", size " + Size(f) + ", stream " + Whole(f + ":s", 9000);
    }
    public static string DataToStream(string name) {
        string f = Dir + @"\" + name, r = Filled(f, 9000);
        IntPtr h = CreateFileW(f, 0x00110080, 7, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
        r += "rename " + St(RenameTo(h, ":s"));
        CloseHandle(h);
        return r + ", file " + Whole(f, 9000);
    }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateHardLinkW(string link, string existing, IntPtr sa);

    // An administrator made legacy.exe as an older driver did: the reparse point is its data. A normal user empties
    // it, writes a symbolic link into a stream, and makes that stream the file's data.
    public static string Legacy(string f) {
        IntPtr h, st;
        string r = "overwrite " + St(NtAt(IntPtr.Zero, @"\??\" + f, 0x100080, 4, 0x200060, out h));
        r += ", stream " + St(NtAt(h, ":s", 0x40110080, 2, 0x60, out st));
        byte[] b = LinkData(@"C:\Windows\win.ini", 0);
        uint w;
        r += ", link written " + WriteFile(st, b, (uint)b.Length, out w, IntPtr.Zero);
        CloseHandle(h);
        r += ", rename " + St(RenameTo(st, "::$DATA"));
        CloseHandle(st);
        IntPtr q = Open(f, 0x80, REPARSE | BACKUP), o = Mem(16384, 0);
        int s = Fsctl(q, 0x900A8, IntPtr.Zero, 0, o, 16384);
        CloseHandle(q);
        return r + ", now a symbolic link " + (s == 0 && (uint)Marshal.ReadInt32(o, 0) == 0xA000000C ? "yes" : "no");
    }
    public static string MakeLegacy(string f) {
        File.WriteAllBytes(f, TagBlock(64));
        IntPtr h = Open(f, 0x100180, REPARSE);
        byte[] nb = Encoding.ASCII.GetBytes("user.DOSATTRIB"), vb = Encoding.ASCII.GetBytes("0x420");
        IntPtr i = Mem(4 + nb.Length + vb.Length, 0);
        Marshal.WriteInt16(i, 0, (short)nb.Length); Marshal.WriteInt16(i, 2, (short)vb.Length);
        Marshal.Copy(nb, 0, IntPtr.Add(i, 4), nb.Length); Marshal.Copy(vb, 0, IntPtr.Add(i, 4 + nb.Length), vb.Length);
        int s = Fsctl(h, 0x22210D, i, (uint)(4 + nb.Length + vb.Length), IntPtr.Zero, 0);
        CloseHandle(h);
        return St(s) + ", " + File.GetAttributes(f) + ", size " + Size(f);
    }

    // The list of reparse points, for administrators. A buffer that is reserved but has no memory must give an error.
    public static string ReparseList() {
        IntPtr h;
        int s = NtAt(IntPtr.Zero, @"\??\C:\$Extend\$Reparse:$R:$INDEX_ALLOCATION", 0x100001, 1, 0x4020, out h);
        if (s != 0) return "open " + St(s);
        IntPtr none = VirtualAlloc(IntPtr.Zero, (UIntPtr)4096, 0x2000, 4), o = Mem(4096, 0);
        IOSB io;
        string r = "open 0x00000000, no memory " + St(NtQueryDirectoryFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, none, 4096, 33, 0, IntPtr.Zero, 1));
        s = NtQueryDirectoryFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, o, 4096, 33, 0, IntPtr.Zero, 1);
        CloseHandle(h);
        return r + ", real buffer " + St(s) + (io.Information.ToInt64() > 0 ? " with entries" : " empty");
    }

    // One thread repeats a request whose answer the driver builds, while others write huge values into that answer.
    public static string AnswerRace(IntPtr h, uint code, bool ioctl, int seconds) {
        IntPtr o = VirtualAlloc(IntPtr.Zero, (UIntPtr)4096, 0x3000, 4);
        IOSB io;
        string first = St(ioctl ? NtDeviceIoControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, IntPtr.Zero, 0, o, 4096)
                                : Fsctl(h, code, IntPtr.Zero, 0, o, 4096));
        bool stop = false;
        Thread[] ts = new Thread[2];
        for (int k = 0; k < ts.Length; k++) {
            ts[k] = new Thread(() => { while (!stop) for (int i = 0; i < 64; i += 4) Marshal.WriteInt32(o, i, 0x7FFF0000); });
            ts[k].Start();
        }
        DateTime end = DateTime.Now.AddSeconds(seconds);
        while (DateTime.Now < end) {
            if (ioctl) NtDeviceIoControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, IntPtr.Zero, 0, o, 4096);
            else Fsctl(h, code, IntPtr.Zero, 0, o, 4096);
        }
        stop = true;
        foreach (Thread th in ts) th.Join();
        CloseHandle(h);
        return first + ", race done";
    }
    public static string DevicesRace(int seconds) { return AnswerRace(NewFile("devices.bin"), 0x2220BA, false, seconds); }
    public static string FilesystemsRace(int seconds) { return AnswerRace(Open(@"\\.\Btrfs", 0, 0), 0x2220DE, true, seconds); }
    public static string ScrubRace(int seconds) {
        bool was;
        RtlAdjustPrivilege(28, true, false, out was);
        return AnswerRace(NewFile("scrub.bin"), 0x2220EA, false, seconds);
    }
}
'@
try { Add-Type -TypeDefinition $code -ErrorAction Stop } catch { Log "$Step compile failed: $($_.Exception.Message)"; exit 1 }
function Run($name, $block) {
    try { Log "$Step $name $(& $block)" } catch { Log "$Step $name threw $($_.Exception.Message)" }
}
switch ($Step) {
    'safe' {
        $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
        Log "safe administrator $admin"
        Run 'ea' { [T]::EaOverflow() }
        Run 'lx' { [T]::Lx() }
        Run 'set-inode' { [T]::SetInode() }
        Run 'xattr' { [T]::Xattrs() }
        Run 'mknod' { [T]::Mknods() }
        Run 'object-id' { [T]::ObjectId() }
        Run 'mklink' { (cmd /c mklink C:\lab\driver-requests\results\mklink-safe.txt C:\lab\driver-requests\results\target.txt 2>&1) -join ' ' }
        Run 'links' { [T]::Links('safe') }
        Run 'dismount' { [T]::Dismount() }
        Run 'ranges' { [T]::Ranges($false) }
        Run 'retrieval' { [T]::Retrieval($false) }
    }
    'developer' {
        Run 'mklink' { (cmd /c mklink C:\lab\driver-requests\results\mklink-dev.txt C:\lab\driver-requests\results\target.txt 2>&1) -join ' ' }
        Run 'links' { [T]::Links('dev') }
    }
    'control' {
        Run 'uuid' { [T]::Control(0x2220E2) }
        Run 'devices' { [T]::Control(0x2220BA) }
        Run 'lock' { [T]::ControlLock() }
    }
    'volume' {
        Run 'file-ids' { [T]::Volume(0x2220A6, 24) }
        Run 'inode-info' { [T]::Volume(0x2220B2, 120) }
        Run 'object-id' { [T]::Volume(0x9009C, 64) }
        Run 'position' { [T]::VolumePosition() }
    }
    'ranges' { Run 'kernel-address' { [T]::Ranges($true) } }
    'retrieval' { Run 'kernel-address' { [T]::Retrieval($true) } }
    'review2' {
        Run 'disk-on-file' { [T]::DiskThroughFile() }
        Run 'volume-guid' { [T]::VolumeGuid() }
        Run 'label-on-file' { [T]::Label() }
        Run 'snapshot-of-c' { [T]::Snapshot() }
        Run 'inode-info' { [T]::InodeInfo() }
        Run 'xattr-names' { [T]::XattrNames() }
        Run 'xattr-list' { [T]::XattrList('C:\lab\driver-requests\results\root-owned.txt') }
        Run 'replace-root-owned' { [T]::Replace() }
        Run 'hard-link-private' { [T]::HardLink() }
        Run 'sticky-delete' { [T]::Sticky() }
    }
    'review3' {
        Run 'overwrite' { [T]::Overwrite() }
        Run 'identify' { [T]::Identify() }
        Run 'reparse-rewrite' { [T]::Rewrite($false) }
        Run 'reparse-broken' { [T]::Rewrite($true) }
        Run 'stream-rename' { [T]::StreamRename() }
        Run 'delete-reparse' { [T]::DeleteReparse() }
        Run 'inherited' { [T]::Inherited('C:\lab\driver-requests\results\inherited.txt') }
        Run 'given-rules' { [T]::Given('C:\lab\driver-requests\results\given') }
        Run 'txf-mark' { [T]::TxfMark() }
    }
    'usage' { Run 'race' { [T]::UsageRace(90) } }
    'review4-subvol' { Run 'subvol-ident' { [T]::SubvolIdent() }; Run 'subvol-race' { [T]::SubvolRace(30) } }
    'review4-reparse' { Run 'big' { [T]::BigReparse() } }
    'review4-ea' { Run 'big' { [T]::BigEa() } }
    'review4-sd' { Run 'big' { [T]::BigSd() } }
    'review4-stream' {
        Run 'to-data' { [T]::StreamToData('to-data.txt', $false) }
        Run 'to-data-old-handle' { [T]::StreamToData('old-handle.txt', $true) }
        Run 'to-stream' { [T]::DataToStream('to-stream.txt') }
    }
    'review4-legacy' { Run 'legacy' { [T]::Legacy('C:\lab\driver-requests\results\legacy.exe') }; Run 'list' { [T]::ReparseList() } }
    'review4-races' { Run 'devices' { [T]::DevicesRace(30) }; Run 'filesystems' { [T]::FilesystemsRace(30) } }
    'admin4' {
        Run 'legacy' { [T]::MakeLegacy('C:\lab\driver-requests\results\legacy.exe') }
        Run 'list' { [T]::ReparseList() }
        Run 'scrub-race' { [T]::ScrubRace(30) }
        Run 'inherited-rules' { [T]::InheritedSd() }
    }
    'admin3' {
        Run 'linux-home' { [T]::LinuxOne('C:\lab\driver-requests\home2', 1000, 0x41ED) + ', ' + [T]::LinuxOne('C:\lab\driver-requests\home2\shared.txt', 1000, 0x81B6) }
        Run 'trailing-backslash' { New-Item -ItemType Directory -Force C:\lab\driver-requests\slash | Out-Null; Set-Content C:\lab\driver-requests\slash\f.txt 'x'; [T]::Slash('C:\lab\driver-requests\slash', "$env:LOCALAPPDATA\Microsoft\WindowsApps\winget.exe") }
    }
    'mknod' { Run 'inode' { [T]::MknodInode() } }
    'zero' { Run 'past-the-end' { [T]::Zero() } }
    'csum' { Run 'reserved-space' { [T]::Csum() } }
    'admin' {
        Run 'linux-home' { [T]::LinuxOne('C:\lab\driver-requests\home', 1000, 0x41C0) + ', ' + [T]::LinuxOne('C:\lab\driver-requests\home\notes.txt', 1000, 0x81A4) }
        Run 'sticky' { [T]::LinuxOne('C:\lab\driver-requests\tmp', 0, 0x43FF) + ', ' + [T]::LinuxOne('C:\lab\driver-requests\tmp\other.txt', 1000, 0x81B6) }
        Run 'root-owned' { [T]::RootOwned('C:\lab\driver-requests\results\root-owned.txt') }
        Run 'restore-link' { [T]::RestoreLink() }
    }
}
