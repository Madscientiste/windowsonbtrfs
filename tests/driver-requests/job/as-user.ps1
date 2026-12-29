# Runs as a normal Windows user. Each case sends one request to btrfs.sys and says what came back.
param([string]$Step)
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
function Log($t) { $port.Write("`nWINDOWS $t`n"); $port.BaseStream.Flush() }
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

    static readonly IntPtr Bad = new IntPtr(-1);
    const uint OPEN_EXISTING = 3, CREATE_ALWAYS = 2, BACKUP = 0x02000000, REPARSE = 0x00200000, OVERLAPPED = 0x40000000;
    const string Dir = @"C:\lab\results";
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
        Run 'mklink' { (cmd /c mklink C:\lab\results\mklink-safe.txt C:\lab\results\target.txt 2>&1) -join ' ' }
        Run 'links' { [T]::Links('safe') }
        Run 'dismount' { [T]::Dismount() }
        Run 'ranges' { [T]::Ranges($false) }
        Run 'retrieval' { [T]::Retrieval($false) }
    }
    'developer' {
        Run 'mklink' { (cmd /c mklink C:\lab\results\mklink-dev.txt C:\lab\results\target.txt 2>&1) -join ' ' }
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
}
$port.Close()
