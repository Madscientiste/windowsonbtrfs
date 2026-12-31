using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

// Asks for new names below plain.txt, which is a file and not a folder, and moves folders into themselves. The wanted
// errors come from NTFS.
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
    const int Denied = unchecked((int)0xC0000022); // STATUS_ACCESS_DENIED: Windows holds the inner folder open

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

    static int Refused(int error) { return error == 0 ? 1 : 0; }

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
    static int ByHandle(int type, string path, string folder, string name, byte flags = 0)
    {
        var text = Encoding.Unicode.GetBytes(name);
        var info = new byte[20 + text.Length + 2];
        using (var parent = Open(folder, 0x100001))
        using (var h = Open(path, 0x110000))
        {
            if (h.IsInvalid || parent.IsInvalid) return Marshal.GetLastWin32Error();
            info[0] = flags;
            BitConverter.GetBytes(parent.DangerousGetHandle().ToInt64()).CopyTo(info, 8);
            BitConverter.GetBytes(text.Length).CopyTo(info, 16);
            text.CopyTo(info, 20);
            return NtSetInformationFile(h, new IntPtr[2], info, info.Length, type);
        }
    }

    // Both moves would make a loop that no path leads to. Gives the number of times that both, or none, were accepted.
    static int IntoEachOther(string left, string right)
    {
        int wrong = 0;
        for (int i = 0; i < 300; i++)
        {
            Directory.CreateDirectory(left);
            Directory.CreateDirectory(right);
            var start = new Barrier(2);
            var a = Task.Run(() => { start.SignalAndWait(); return MoveFileEx(left, right + @"\left", 0); });
            var b = Task.Run(() => { start.SignalAndWait(); return MoveFileEx(right, left + @"\right", 0); });
            if (a.Result == b.Result) wrong++;
            if (Directory.Exists(left)) Directory.Delete(left, true);
            if (Directory.Exists(right)) Directory.Delete(right, true);
        }
        return wrong;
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
        // The driver already refuses these when Windows opens the target, so its error is another one than on NTFS.
        Case("no rename below a stream", 0, () => Refused(Error(MoveFileEx(mover, plain + @":stream\x", 0))));
        foreach (int type in new[] { 10, 65, 11, 72 })
        {
            Case("no request " + type + " with a handle of the file", 0, () => Refused(ByHandle(type, mover, plain, "x")));
            Case("no request " + type + " with a handle of the stream", 0, () => Refused(ByHandle(type, mover, plain + ":stream", "x")));
        }

        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Case("rename in a transaction", 87, () => Error(MoveFileTransacted(mover, plain + @"\x", IntPtr.Zero, IntPtr.Zero, 0, t)));
        Case("link in a transaction", 87, () => Error(CreateHardLinkTransacted(plain + @"\x", mover, IntPtr.Zero, t)));
        Case("rollback", 0, () => Error(RollbackTransaction(t)));

        string folder = root + @"\folder", deep = folder + @"\deep";
        Directory.CreateDirectory(deep);
        File.WriteAllText(deep + @"\kept.txt", "kept");
        Case("move a folder into itself", 87, () => Error(MoveFileEx(folder, folder + @"\x", 0)));
        Case("move a folder into its own folder", 5, () => Error(MoveFileEx(folder, deep + @"\x", 0)));
        foreach (var way in new[] { new[] { 10, 0 }, new[] { 65, 0 }, new[] { 65, 2 } }) // 2 has the rules of POSIX
        {
            string how = "request " + way[0] + ", flags " + way[1] + ": ";
            Case(how + "a folder into itself", Invalid, () => ByHandle(way[0], folder, folder, "x", (byte)way[1]));
            Case(how + "a folder into its own folder", Denied, () => ByHandle(way[0], folder, deep, "x", (byte)way[1]));
            Case(how + "a folder to its own name", 0, () => ByHandle(way[0], folder, root, "folder", (byte)way[1]));
            Case(how + "a folder to other letters", 0, () => ByHandle(way[0], folder, root, "FOLDER", (byte)way[1]));
        }
        Case("a folder to its own name", 0, () => Error(MoveFileEx(folder, folder, 0)));
        Case("a folder back to small letters", 0, () => Error(MoveFileEx(folder, folder, 0)));
        Case("move two folders into each other at once, 300 times", 0, () => IntoEachOther(root + @"\left", root + @"\right"));
        t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Case("move a folder into itself in a transaction", 87, () => Error(MoveFileTransacted(folder, folder + @"\x", IntPtr.Zero, IntPtr.Zero, 0, t)));
        Case("rollback of that", 0, () => Error(RollbackTransaction(t)));
        Case("the folder keeps its files", 0, () => File.ReadAllText(deep + @"\kept.txt") == "kept" ? 0 : 1);

        Case("the files are whole", 0, () => File.ReadAllText(plain) == "plain" && Text(plain + ":stream") == "stream" && File.ReadAllText(mover) == "mover" ? 0 : 1);
        Case("the file can still move", 0, () => Error(MoveFileEx(mover, folder + @"\moved.txt", 0)));
        return failed;
    }

    // The drive starts in the subvolume "top", and $Root leads to the whole disk. So $Root\top is the drive's own top folder.
    public static int RunTop(string drive)
    {
        failed = 0;
        string top = drive + @"$Root\top";
        Case("$Root shows the top folder again", 0, () => Directory.GetDirectories(drive + "$Root")[0] == top ? 0 : 1);
        // Nothing opens "deep" through $Root first, or the driver refuses the move for that reason.
        Case("move the top folder into its own folder", 87, () => Error(MoveFileEx(top, drive + @"deep\x", 0)));
        Case("the top folder keeps its files", 0, () => File.Exists(drive + @"deep\kept.txt") ? 0 : 1);
        return failed;
    }
}
