using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

// Some threads list a folder. Others make, rename and delete junctions, symbolic links, folders and pipes in it.
public static class ListWhileDeleting
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode, Pack = 4)]
    struct Found
    {
        public uint attributes;
        public long created, read, written;
        public uint sizeHigh, sizeLow, tag, reserved;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 14)] public string shortName;
    }

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr FindFirstFile(string pattern, out Found found);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool FindNextFile(IntPtr search, out Found found);
    [DllImport("kernel32")]
    static extern bool FindClose(IntPtr search);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateSymbolicLink(string name, string target, uint flags);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle h, uint code, byte[] data, int size, IntPtr answer, int answerSize, out int got, IntPtr overlapped);
    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle h, IntPtr done, IntPtr routine, IntPtr context, IntPtr[] io, uint code, byte[] data, int size, IntPtr answer, int answerSize);

    const int Kept = 100; // more links than one answer of the driver has room for
    const uint Junction = 0xA0000003, SymbolicLink = 0xA000000C;

    static readonly long[] done = new long[5];
    static string folder, error;
    static bool stop;

    static SafeFileHandle Open(string path, uint access) { return CreateFile(path, access, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero); }

    static void MakeJunction(string path)
    {
        Directory.CreateDirectory(path);
        byte[] target = Encoding.Unicode.GetBytes(@"\??\C:\Windows");
        var data = new byte[20 + target.Length];
        BitConverter.GetBytes(Junction).CopyTo(data, 0);
        BitConverter.GetBytes((short)(12 + target.Length)).CopyTo(data, 4);
        BitConverter.GetBytes((short)target.Length).CopyTo(data, 10);
        BitConverter.GetBytes((short)(target.Length + 2)).CopyTo(data, 12);
        target.CopyTo(data, 16);
        int got;
        using (var h = Open(path, 0x40000000)) // FSCTL_SET_REPARSE_POINT
            if (!DeviceIoControl(h, 0x900A4, data, data.Length, IntPtr.Zero, 0, out got, IntPtr.Zero)) throw new Exception("no junction: error " + Marshal.GetLastWin32Error());
    }

    // FSCTL_BTRFS_MKNOD makes a pipe of Linux. NTFS doesn't know it.
    static int MakePipe(SafeFileHandle parent, string name)
    {
        byte[] text = Encoding.Unicode.GetBytes(name);
        var data = new byte[26 + text.Length];
        data[8] = 5;
        BitConverter.GetBytes((short)text.Length).CopyTo(data, 24);
        text.CopyTo(data, 26);
        return NtFsControlFile(parent, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new IntPtr[2], 0x222101, data, data.Length, IntPtr.Zero, 0);
    }

    static void List()
    {
        Found f;
        int kept = 0;
        IntPtr search = FindFirstFile(folder + @"\*", out f);
        do
        {
            bool link = (f.attributes & 0x400) != 0;
            // The tag can be 0 for a link that is just being made or deleted.
            if (f.name.StartsWith("kept") && link && f.tag == Junction) kept++;
            else if (f.name.StartsWith("kept") || (link && f.tag != 0 && f.tag != (f.name[0] == 's' ? SymbolicLink : Junction)))
                throw new Exception("wrong tag " + f.tag.ToString("X") + " for " + f.name);
        } while (FindNextFile(search, out f));
        FindClose(search);
        if (kept != Kept) throw new Exception("the list has " + kept + " of " + Kept + " kept junctions");
    }

    static void Start(int kind, Action<string> once)
    {
        int id = 0;
        string name = @"\" + "ljsdp"[kind] + Guid.NewGuid().ToString("N").Substring(0, 6) + "-";
        new Thread(() =>
        {
            try { for (; !stop; Interlocked.Increment(ref done[kind])) once(folder + name + id++); }
            catch (Exception e) { error = error ?? e.Message; }
        }) { IsBackground = true }.Start();
    }

    public static void Run(string where, string results, int seconds)
    {
        folder = where;
        for (int i = 0; i < Kept; i++) MakeJunction(folder + @"\kept" + i);
        for (int i = 0; i < 4; i++) Start(0, path => List());
        for (int i = 0; i < 3; i++) Start(1, path => { MakeJunction(path); Directory.Move(path, path + "x"); Directory.Delete(path + "x"); });
        Start(2, path =>
        {
            if (!CreateSymbolicLink(path, @"C:\Windows", 3)) throw new Exception("no symbolic link: error " + Marshal.GetLastWin32Error());
            Directory.Delete(path);
        });
        Start(3, path => { Directory.CreateDirectory(path); Directory.Delete(path); });
        var parent = Open(folder, 0x100003);
        if (MakePipe(parent, "first") == 0) Start(4, path =>
        {
            int status = MakePipe(parent, Path.GetFileName(path));
            if (status != 0) throw new Exception("no pipe: 0x" + status.ToString("X8"));
            File.Delete(path);
        });

        var clock = Stopwatch.StartNew();
        var before = new long[done.Length];
        while (clock.Elapsed.TotalSeconds < seconds && error == null)
        {
            Thread.Sleep(10000);
            for (int i = 0; i < done.Length; i++)
            {
                if (done[i] == before[i] && (i < 4 || before[i] > 0)) error = error ?? "one kind of work stands still for 10 seconds";
                before[i] = done[i];
            }
            string counts = done[0] + " lists, " + done[1] + " junctions, " + done[2] + " symbolic links, " + done[3] + " folders, " + done[4] + " pipes";
            File.AppendAllText(results, (error ?? "after " + (int)clock.Elapsed.TotalSeconds + " s") + ": " + counts + "\r\n");
        }
        stop = true;
        File.AppendAllText(results, (error == null ? "PASS" : "FAIL") + "\r\n");
    }
}
