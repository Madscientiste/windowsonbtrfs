using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

// Asks for new names below plain.txt, which is a file and not a folder. The wanted errors come from NTFS.
public static class BelowFile
{
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateDirectory(string name, IntPtr sa);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateHardLink(string name, string file, IntPtr sa);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool MoveFileEx(string from, string to, uint flags);
    [DllImport("ktmw32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateTransaction(IntPtr security, IntPtr uow, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32", SetLastError = true)]
    static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool MoveFileTransacted(string from, string to, IntPtr progress, IntPtr data, uint flags, IntPtr transaction);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateHardLinkTransacted(string name, string file, IntPtr sa, IntPtr transaction);
    [DllImport("ntdll")]
    static extern int NtSetInformationFile(SafeFileHandle h, IntPtr[] io, byte[] info, int length, int type);

    const int Invalid = unchecked((int)0xC000000D); // STATUS_INVALID_PARAMETER, 87 for most programs

    static string log;
    static int failed;

    static void Case(string what, int wanted, Func<int> run)
    {
        Write("START " + what);
        int got = run();
        if (got != wanted) failed++;
        Write((got == wanted ? "PASS " : "FAIL ") + what + ": " + (got < 0 ? "0x" + got.ToString("X8") : got.ToString()));
    }

    static void Write(string line)
    {
        using (var file = new FileStream(log, FileMode.Append))
        {
            var text = Encoding.ASCII.GetBytes(line + "\r\n");
            file.Write(text, 0, text.Length);
            file.Flush(true);
        }
    }

    static int Error(bool ok) { return ok ? 0 : Marshal.GetLastWin32Error(); }

    static SafeFileHandle Open(string path, uint access) { return CreateFile(path, access, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero); }

    static string Text(string path)
    {
        using (var h = Open(path, 0x80000000))
        using (var file = new StreamReader(new FileStream(h, FileAccess.Read))) return file.ReadToEnd();
    }

    static int Create(string path)
    {
        using (var h = CreateFile(path, 0x40000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero)) return Error(!h.IsInvalid);
    }

    // The rename and link requests as a program sends them with an open handle in place of the folder's path.
    static int ByHandle(int type, string path, string folder, string name)
    {
        var text = Encoding.Unicode.GetBytes(name);
        var info = new byte[20 + text.Length + 2];
        using (var parent = Open(folder, 0x100001))
        using (var h = Open(path, 0x110000))
        {
            if (h.IsInvalid || parent.IsInvalid) return Marshal.GetLastWin32Error();
            BitConverter.GetBytes(parent.DangerousGetHandle().ToInt64()).CopyTo(info, 8);
            BitConverter.GetBytes(text.Length).CopyTo(info, 16);
            text.CopyTo(info, 20);
            return NtSetInformationFile(h, new IntPtr[2], info, info.Length, type);
        }
    }

    public static int Run(string root, string results)
    {
        log = results;
        Directory.CreateDirectory(root + @"\folder");
        string plain = root + @"\plain.txt", mover = root + @"\mover.txt";
        File.WriteAllText(plain, "plain");
        using (var h = CreateFile(plain + ":stream", 0x40000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero))
        using (var file = new StreamWriter(new FileStream(h, FileAccess.Write))) file.Write("stream");
        File.WriteAllText(mover, "mover");

        Case("new file", 3, () => Create(plain + @"\x"));
        Case("new stream", 3, () => Create(plain + @"\x:s"));
        Case("new folder", 3, () => Error(CreateDirectory(plain + @"\x", IntPtr.Zero)));
        Case("rename a file", 87, () => Error(MoveFileEx(mover, plain + @"\x", 0)));
        Case("rename a file, replace", 87, () => Error(MoveFileEx(mover, plain + @"\x", 1)));
        Case("rename a file, two levels", 3, () => Error(MoveFileEx(mover, plain + @"\x\y", 0)));
        Case("rename a folder", 87, () => Error(MoveFileEx(root + @"\folder", plain + @"\x", 0)));
        Case("rename the file below itself", 87, () => Error(MoveFileEx(plain, plain + @"\x", 0)));
        Case("link", 87, () => Error(CreateHardLink(plain + @"\x", mover, IntPtr.Zero)));
        Case("rename below a stream", 87, () => Error(MoveFileEx(mover, plain + @":stream\x", 0)));
        foreach (int type in new[] { 10, 65, 11, 72 })
        {
            Case("request " + type + " with a handle of the file", Invalid, () => ByHandle(type, mover, plain, "x"));
            Case("request " + type + " with a handle of the stream", Invalid, () => ByHandle(type, mover, plain + ":stream", "x"));
        }

        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Case("rename in a transaction", 87, () => Error(MoveFileTransacted(mover, plain + @"\x", IntPtr.Zero, IntPtr.Zero, 0, t)));
        Case("link in a transaction", 87, () => Error(CreateHardLinkTransacted(plain + @"\x", mover, IntPtr.Zero, t)));
        Case("rollback", 0, () => Error(RollbackTransaction(t)));

        Case("the files are whole", 0, () => File.ReadAllText(plain) == "plain" && Text(plain + ":stream") == "stream" && File.ReadAllText(mover) == "mover" ? 0 : 1);
        Case("the file can still move", 0, () => Error(MoveFileEx(mover, root + @"\folder\moved.txt", 0)));
        return failed;
    }
}
