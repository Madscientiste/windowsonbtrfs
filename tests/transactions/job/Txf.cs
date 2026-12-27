using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Microsoft.Win32.SafeHandles;

/// Changes files inside a transaction, then looks at what is left after a commit, a rollback,
/// or the death of the program.
public static class Txf
{
    const uint Read = 0x80000000, Write = 0x40000000, ShareAll = 7;
    const uint CreateNew = 1, CreateAlways = 2, OpenExisting = 3;

    [DllImport("ktmw32.dll", SetLastError = true)]
    static extern IntPtr CreateTransaction(IntPtr security, IntPtr uow, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32.dll", SetLastError = true)]
    static extern bool CommitTransaction(IntPtr transaction);
    [DllImport("ktmw32.dll", SetLastError = true)]
    static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileTransacted(string name, uint access, uint share, IntPtr security, uint how, uint flags,
        IntPtr template, IntPtr transaction, IntPtr version, IntPtr extended);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileTransacted(string from, string to, IntPtr progress, IntPtr data, uint flags, IntPtr transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool DeleteFileTransacted(string name, IntPtr transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateDirectoryTransacted(string template, string name, IntPtr security, IntPtr transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool RemoveDirectoryTransacted(string name, IntPtr transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateHardLinkTransacted(string name, string existing, IntPtr security, IntPtr transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetFileAttributesTransacted(string name, uint attributes, IntPtr transaction);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileEx(string from, string to, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool DeleteFile(string name);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateDirectory(string name, IntPtr security);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool RemoveDirectory(string name);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateHardLink(string name, string existing, IntPtr security);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetFileAttributes(string name, uint attributes);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle handle);

    // Each change, inside the transaction t, or without one when t is zero.
    static SafeFileHandle Open(string name, uint how, IntPtr t)
    {
        return t == IntPtr.Zero ? CreateFile(name, Read | Write, ShareAll, IntPtr.Zero, how, 0, IntPtr.Zero)
            : CreateFileTransacted(name, Read | Write, ShareAll, IntPtr.Zero, how, 0, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero);
    }
    static bool Move(string from, string to, uint flags, IntPtr t)
    {
        return t == IntPtr.Zero ? MoveFileEx(from, to, flags) : MoveFileTransacted(from, to, IntPtr.Zero, IntPtr.Zero, flags, t);
    }
    static bool Delete(string name, IntPtr t) { return t == IntPtr.Zero ? DeleteFile(name) : DeleteFileTransacted(name, t); }
    static bool MakeFolder(string name, IntPtr t) { return t == IntPtr.Zero ? CreateDirectory(name, IntPtr.Zero) : CreateDirectoryTransacted(null, name, IntPtr.Zero, t); }
    static bool DeleteFolder(string name, IntPtr t) { return t == IntPtr.Zero ? RemoveDirectory(name) : RemoveDirectoryTransacted(name, t); }
    static bool Link(string name, string existing, IntPtr t)
    {
        return t == IntPtr.Zero ? CreateHardLink(name, existing, IntPtr.Zero) : CreateHardLinkTransacted(name, existing, IntPtr.Zero, t);
    }
    static bool Flags(string name, uint flags, IntPtr t) { return t == IntPtr.Zero ? SetFileAttributes(name, flags) : SetFileAttributesTransacted(name, flags, t); }

    static void Need(bool ok, string what)
    {
        if (!ok) throw new Exception(what + ": error " + Marshal.GetLastWin32Error());
    }

    static byte[] Bytes(int seed, int length)
    {
        var b = new byte[length];
        new Random(seed).NextBytes(b);
        return b;
    }

    /// The files every case starts from. Some are small enough to live inside the index, some are not.
    public static void Seed(string d)
    {
        Directory.CreateDirectory(d);
        foreach (string name in new[] { "overwrite.txt", "append.txt", "delete.txt", "from.txt", "onto.txt", "linked.txt", "again.txt", "flags.txt", "tiny.txt" })
            File.WriteAllBytes(Path.Combine(d, name), Bytes(name.Length, name == "tiny.txt" ? 100 : 30000));
        File.WriteAllBytes(Path.Combine(d, "big.bin"), Bytes(7, 3000000));
        File.WriteAllBytes(Path.Combine(d, "shrink.bin"), Bytes(8, 3000000));
        Directory.CreateDirectory(Path.Combine(d, "folder"));
        File.WriteAllBytes(Path.Combine(d, "folder", "inside.txt"), Bytes(1, 5000));
        File.WriteAllBytes(Path.Combine(d, "folder", "rename.txt"), Bytes(2, 5000));
        Directory.CreateDirectory(Path.Combine(d, "empty"));
        Directory.CreateDirectory(Path.Combine(d, "deep", "sub"));
        File.WriteAllBytes(Path.Combine(d, "deep", "file.txt"), Bytes(3, 5000));
        File.WriteAllBytes(Path.Combine(d, "deep", "sub", "leaf.txt"), Bytes(4, 5000));
    }

    static void WriteAt(string name, IntPtr t, uint how, long offset, byte[] data, long newLength)
    {
        using (SafeFileHandle h = Open(name, how, t))
        {
            Need(!h.IsInvalid, "open " + name);
            using (var f = new FileStream(h, FileAccess.ReadWrite))
            {
                f.Position = offset < 0 ? f.Length : offset;
                f.Write(data, 0, data.Length);
                if (newLength >= 0) f.SetLength(newLength);
            }
        }
    }

    /// The mix of changes that Windows' installer makes: new files, new content, renames, deletes and links.
    /// With t zero, the same changes without a transaction.
    public static void Change(string d, IntPtr t)
    {
        Func<string, string> p = name => Path.Combine(d, name);
        WriteAt(p("new.txt"), t, CreateNew, 0, Bytes(100, 40000), -1);
        WriteAt(p("overwrite.txt"), t, CreateAlways, 0, Bytes(101, 1000), -1);
        WriteAt(p("append.txt"), t, OpenExisting, -1, Bytes(102, 9000), -1);
        WriteAt(p("tiny.txt"), t, OpenExisting, 10, Bytes(103, 20), -1);
        WriteAt(p("big.bin"), t, OpenExisting, 1000000, Bytes(104, 70000), -1);
        WriteAt(p("shrink.bin"), t, OpenExisting, 0, Bytes(105, 10), 1000000);
        Need(Delete(p("delete.txt"), t), "delete");
        Need(Move(p("from.txt"), p("onto.txt"), 1, t), "rename over a file");
        Need(Move(p(@"folder\rename.txt"), p("renamed.txt"), 0, t), "rename to another folder");
        Need(Link(p("link.txt"), p("linked.txt"), t), "hard link");
        Need(Delete(p("again.txt"), t), "delete before a new file of that name");
        WriteAt(p("again.txt"), t, CreateNew, 0, Bytes(106, 50), -1);
        Need(Flags(p("flags.txt"), 0x21, t), "read-only flag");
        WriteAt(p("temp.tmp"), t, CreateNew, 0, Bytes(107, 20000), -1);
        Need(Delete(p("temp.tmp"), t), "delete a file of the transaction");
        Need(MakeFolder(p("newfolder"), t), "new folder");
        WriteAt(p(@"newfolder\file.txt"), t, CreateNew, 0, Bytes(108, 300), -1);
        Need(Move(p("folder"), p("moved"), 0, t), "rename a folder");
        WriteAt(p(@"moved\inside.txt"), t, OpenExisting, 0, Bytes(109, 6000), -1);
        Need(DeleteFolder(p("empty"), t), "delete a folder");
        WriteAt(p("renamed.txt"), t, OpenExisting, -1, Bytes(110, 10), -1);
        Need(Move(p("renamed.txt"), p("twice.txt"), 0, t), "second rename");
        // Changes below a folder, and then the folder goes somewhere else.
        WriteAt(p(@"deep\sub\leaf.txt"), t, OpenExisting, 100, Bytes(113, 8000), -1);
        Need(Delete(p(@"deep\file.txt"), t), "delete in a folder that moves later");
        Need(Move(p("deep"), p(@"moved\deep"), 0, t), "move a folder into another folder");
        WriteAt(p(@"moved\deep\sub\new.txt"), t, CreateNew, 0, Bytes(114, 700), -1);
    }

    /// One line per file: name, flags, size and content. With the time of the last write when asked.
    public static string State(string d, bool times)
    {
        var lines = new List<string>();
        using (var sha = SHA256.Create())
        {
            foreach (string e in Directory.GetFileSystemEntries(d, "*", SearchOption.AllDirectories))
            {
                var info = new FileInfo(e);
                // Not the "archive" flag of a folder: the btrfs driver shows it or not, with or without a transaction.
                bool folder = (info.Attributes & FileAttributes.Directory) != 0;
                string line = e.Substring(d.Length + 1) + " " + ((int)info.Attributes & ~(folder ? 0x2020 : 0x2000)).ToString("x");
                if (!folder)
                {
                    byte[] data = File.ReadAllBytes(e);
                    line += " " + data.Length + " " + BitConverter.ToString(sha.ComputeHash(data)).Replace("-", "").Substring(0, 16);
                    if (times) line += " " + info.LastWriteTimeUtc.Ticks;
                }
                lines.Add(line);
            }
        }
        lines.Sort(StringComparer.Ordinal);
        return string.Join("\n", lines);
    }

    static string Compare(string name, string want, string got)
    {
        if (want == got) return "PASS  " + name;
        var a = new HashSet<string>(want.Split('\n'));
        var b = new HashSet<string>(got.Split('\n'));
        var text = new StringBuilder("FAIL  " + name);
        foreach (string line in want.Split('\n')) if (!b.Contains(line)) text.Append("\n      expected: " + line);
        foreach (string line in got.Split('\n')) if (!a.Contains(line)) text.Append("\n      found:    " + line);
        return text.ToString();
    }

    static IntPtr Begin()
    {
        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Need(t != new IntPtr(-1), "CreateTransaction");
        return t;
    }

    /// The changes inside one transaction, confirmed or cancelled.
    public static void Transact(string d, bool commit)
    {
        IntPtr t = Begin();
        Change(d, t);
        Need(commit ? CommitTransaction(t) : RollbackTransaction(t), commit ? "commit" : "rollback");
        CloseHandle(t);
    }

    /// Returns once everything written so far is safe on the disk.
    public static void FlushDrive(string letter)
    {
        using (SafeFileHandle h = CreateFile(@"\\.\" + letter + ":", Read | Write, 3, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            Need(!h.IsInvalid, "open the drive");
            Need(FlushFileBuffers(h), "flush the drive");
        }
    }

    /// Saves the whole drive again and again, so that a power cut finds half of a transaction on the disk.
    public static void KeepFlushing(string letter)
    {
        var thread = new System.Threading.Thread(() => { while (true) { FlushDrive(letter); System.Threading.Thread.Sleep(20); } });
        thread.IsBackground = true;
        thread.Start();
    }

    /// Runs in a second program: changes the files, keeps some open, and dies without a word.
    public static void Die(string d)
    {
        IntPtr t = Begin();
        Change(d, t);
        SafeFileHandle open = CreateFileTransacted(Path.Combine(d, "append.txt"), Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero);
        var f = new FileStream(open, FileAccess.ReadWrite);
        f.Write(Bytes(111, 100000), 0, 100000);
        f.Flush();
        Process.GetCurrentProcess().Kill();
    }

    public static string Run(string root, string script)
    {
        var results = new List<string>();
        foreach (string kind in new[] { "commit", "rollback", "die", "rollback with a file open", "commit twice" })
        {
            string d = Path.Combine(root, kind.Replace(' ', '-')), plain = d + "-plain";
            try
            {
                Seed(d);
                Seed(plain);
                string before = State(d, true);
                bool commit = kind.StartsWith("commit");
                if (kind == "die")
                {
                    var child = Process.Start(new ProcessStartInfo("powershell.exe", "-NoProfile -ExecutionPolicy Bypass -File \"" + script + "\" -Die \"" + d + "\"") { UseShellExecute = false });
                    child.WaitForExit();
                }
                else
                {
                    IntPtr t = Begin();
                    Change(d, t);
                    FileStream open = null;
                    if (kind.EndsWith("open"))
                    {
                        open = new FileStream(CreateFileTransacted(Path.Combine(d, "append.txt"), Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero), FileAccess.ReadWrite);
                        open.Write(Bytes(111, 100000), 0, 100000);
                        open.Flush();
                    }
                    Need(commit ? CommitTransaction(t) : RollbackTransaction(t), kind);
                    CloseHandle(t);
                    if (open != null) try { open.Dispose(); } catch (IOException) { }
                    if (kind == "commit twice")
                    {
                        // A second transaction on the result of the first, cancelled.
                        string between = State(d, true);
                        t = Begin();
                        WriteAt(Path.Combine(d, "new.txt"), t, OpenExisting, 5, Bytes(112, 5), -1);
                        Need(DeleteFileTransacted(Path.Combine(d, "twice.txt"), t), "delete");
                        Need(RollbackTransaction(t), "rollback");
                        CloseHandle(t);
                        results.Add(Compare("a rollback after a commit keeps the commit", between, State(d, true)));
                    }
                }
                if (commit)
                {
                    Change(plain, IntPtr.Zero);
                    results.Add(Compare(kind + ": the same files as without a transaction", State(plain, false), State(d, false)));
                }
                else
                {
                    string after = State(d, true);
                    // A dead program's transaction is cancelled a moment after it is gone.
                    for (int i = 0; i < 50 && after != before && kind == "die"; i++) { System.Threading.Thread.Sleep(100); after = State(d, true); }
                    results.Add(Compare(kind + ": every file as it was", before, after));
                }
            }
            catch (Exception e)
            {
                results.Add("FAIL  " + kind + ": " + e.Message);
            }
        }
        return string.Join("\r\n", results);
    }
}
