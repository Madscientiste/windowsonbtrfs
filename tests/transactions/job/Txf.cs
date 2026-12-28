using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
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
    [DllImport("ntdll.dll")]
    static extern int NtFsControlFile(SafeFileHandle handle, IntPtr ev, IntPtr apc, IntPtr context, out IoStatus status, uint code, byte[] input, int inputLength, IntPtr output, int outputLength);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref int data, int length);
    [DllImport("ntdll.dll")]
    static extern int NtSetEaFile(SafeFileHandle handle, out IoStatus status, byte[] buffer, int length);
    [DllImport("ntdll.dll")]
    static extern int NtQueryEaFile(SafeFileHandle handle, out IoStatus status, byte[] buffer, int length, bool single, IntPtr list, int listLength, IntPtr index, bool restart);

    [StructLayout(LayoutKind.Sequential)]
    struct IoStatus { public IntPtr Status; public IntPtr Information; }

    const uint Backup = 0x02000000, DeleteOnClose = 0x04000000;
    const uint SetXattr = 0x22210d, CreateSubvol = 0x2220a9; // requests of the btrfs driver

    // Each change, inside the transaction t, or without one when t is zero.
    static SafeFileHandle Open(string name, uint how, IntPtr t) { return Open(name, how, t, Read | Write, 0); }
    static SafeFileHandle Open(string name, uint how, IntPtr t, uint access, uint flags)
    {
        return t == IntPtr.Zero ? CreateFile(name, access, ShareAll, IntPtr.Zero, how, flags, IntPtr.Zero)
            : CreateFileTransacted(name, access, ShareAll, IntPtr.Zero, how, flags, IntPtr.Zero, t, IntPtr.Zero, IntPtr.Zero);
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

    // An extended attribute, the kind that the Linux subsystem and the installer put on files.
    /// Returns the status of the request: 0 when the attribute is set.
    static int SetEa(string name, IntPtr t, string ea, byte[] value)
    {
        var b = new byte[8 + ea.Length + 1 + value.Length];
        b[5] = (byte)ea.Length;
        b[6] = (byte)value.Length;
        Encoding.ASCII.GetBytes(ea).CopyTo(b, 8);
        value.CopyTo(b, 8 + ea.Length + 1);
        using (SafeFileHandle h = Open(name, OpenExisting, t))
        {
            Need(!h.IsInvalid, "open " + name);
            IoStatus io;
            return NtSetEaFile(h, out io, b, b.Length);
        }
    }

    static string Ea(string name)
    {
        using (SafeFileHandle h = CreateFile(name, 0x88, ShareAll, IntPtr.Zero, OpenExisting, Backup, IntPtr.Zero))
        {
            if (h.IsInvalid) return "?";
            var b = new byte[65536];
            IoStatus io;
            if (NtQueryEaFile(h, out io, b, b.Length, false, IntPtr.Zero, 0, IntPtr.Zero, true) != 0) return "-";
            using (var sha = SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(b, 0, (int)io.Information)).Replace("-", "").Substring(0, 8);
        }
    }

    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool GetKernelObjectSecurity(SafeFileHandle handle, int what, byte[] rules, int length, out int needed);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool SetKernelObjectSecurity(SafeFileHandle handle, int what, byte[] rules);

    // One more access rule, through a handle, as the installer does it.
    static void AddRule(string name, IntPtr t)
    {
        using (SafeFileHandle h = Open(name, OpenExisting, t, 0x60000, Backup))
        {
            const int Access = 4;
            int size;
            Need(!h.IsInvalid, "open " + name);
            GetKernelObjectSecurity(h, Access, null, 0, out size);
            var raw = new byte[size];
            Need(GetKernelObjectSecurity(h, Access, raw, size, out size), "read the access rules of " + name);
            var rules = new RawSecurityDescriptor(raw, 0);
            rules.DiscretionaryAcl.InsertAce(0, new CommonAce(AceFlags.None, AceQualifier.AccessAllowed, 1, new SecurityIdentifier(WellKnownSidType.WorldSid, null), false, null));
            raw = new byte[rules.BinaryLength];
            rules.GetBinaryForm(raw, 0);
            Need(SetKernelObjectSecurity(h, Access, raw), "write the access rules of " + name);
        }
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
        Need(SetEa(Path.Combine(d, "linked.txt"), IntPtr.Zero, "LAB", Bytes(5, 40)) == 0, "set an extended attribute");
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
        // Access rules. Extended attributes have their own case: NTFS takes none inside a transaction.
        AddRule(p("flags.txt"), t);
        AddRule(p("newfolder"), t);
    }

    /// One line per file: name, flags, access rules, extended attributes, size and content.
    /// With the times of creation and of the last write when asked.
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
                line += " " + (folder ? (FileSystemSecurity)Directory.GetAccessControl(e) : File.GetAccessControl(e)).GetSecurityDescriptorSddlForm(AccessControlSections.Access | AccessControlSections.Owner);
                line += " " + Ea(e);
                if (!folder)
                {
                    byte[] data = File.ReadAllBytes(e);
                    line += " " + data.Length + " " + BitConverter.ToString(sha.ComputeHash(data)).Replace("-", "").Substring(0, 16);
                    if (times) line += " " + info.CreationTimeUtc.Ticks + " " + info.LastWriteTimeUtc.Ticks;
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
        Begun.Add(t);
        return t;
    }

    static readonly List<IntPtr> Begun = new List<IntPtr>();

    // A case that failed half way leaves its transaction open. Cancel it, so the next case starts clean.
    static void CancelAll()
    {
        foreach (IntPtr t in Begun) RollbackTransaction(t);
        Begun.Clear();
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

    /// Where Step writes. Set by run.ps1.
    public static string Progress;

    // Says which case starts, in a file that is on the disk at once: it tells which case stopped Windows.
    static void Step(string name)
    {
        if (Progress == null) return;
        using (var f = new FileStream(Progress, FileMode.Append, FileAccess.Write, FileShare.Read, 1, FileOptions.WriteThrough))
        {
            byte[] line = Encoding.ASCII.GetBytes(name + "\r\n");
            f.Write(line, 0, line.Length);
            f.Flush(true);
        }
    }

    public static string Run(string root, string script)
    {
        var results = new List<string>();
        foreach (string kind in new[] { "commit", "rollback", "die", "rollback with a file open", "commit twice" })
        {
            string d = Path.Combine(root, kind.Replace(' ', '-')), plain = d + "-plain";
            Step(kind);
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
                    if (open != null)
                    {
                        // A handle that outlives its transaction is of no use any more.
                        bool wrote = true;
                        try { open.Position = 50; open.Write(Bytes(117, 20), 0, 20); open.Flush(); } catch (IOException) { wrote = false; }
                        try { open.Dispose(); } catch (IOException) { }
                        if (wrote) results.Add("FAIL  a write after the rollback was accepted");
                    }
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
                CancelAll();
            }
        }
        foreach (var test in new KeyValuePair<string, Func<string, string>>[] {
            new KeyValuePair<string, Func<string, string>>("read, write, rollback", ReadThenWrite),
            new KeyValuePair<string, Func<string, string>>("delete on close, rollback", DeleteOnCloseRollback),
            new KeyValuePair<string, Func<string, string>>("delete while another program reads", DeleteWhileRead),
            new KeyValuePair<string, Func<string, string>>("rollback while another program reads", RollbackWhileRead),
            new KeyValuePair<string, Func<string, string>>("other programs wait their turn", OtherPrograms),
            new KeyValuePair<string, Func<string, string>>("rollback keeps the other streams", Streams),
            new KeyValuePair<string, Func<string, string>>("extended attributes", Attributes),
            new KeyValuePair<string, Func<string, string>>("a failed transaction can't be committed", FailedCommit),
            new KeyValuePair<string, Func<string, string>>("the undo folders are closed to programs", UndoFolders) })
        {
            string d = Path.Combine(root, "t" + results.Count);
            Step(test.Key);
            try
            {
                Seed(d);
                string problem = test.Value(d);
                results.Add(problem == null ? "PASS  " + test.Key : problem.StartsWith("SKIP") ? problem.Replace("SKIP", "SKIP  " + test.Key + ":") : "FAIL  " + test.Key + ": " + problem);
            }
            catch (Exception e)
            {
                results.Add("FAIL  " + test.Key + ": " + e.Message);
                CancelAll();
            }
        }
        results.AddRange(Notes);
        return string.Join("\r\n", results);
    }

    static readonly List<string> Notes = new List<string>();

    static string Same(string before, string d)
    {
        string text = Compare("", before, State(d, true));
        return text.StartsWith("PASS") ? null : "not every file is as it was" + text.Substring(6);
    }

    /// A read sets up the cache for the handle. Windows then sends the next write by a shorter way.
    static string ReadThenWrite(string d)
    {
        string before = State(d, true), name = Path.Combine(d, "big.bin");
        IntPtr t = Begin();
        using (var f = new FileStream(Open(name, OpenExisting, t), FileAccess.ReadWrite, 1))
        {
            var b = new byte[4096];
            f.Read(b, 0, b.Length);
            f.Position = 8192;
            f.Write(Bytes(120, 4096), 0, 4096);
            f.Position = 100;
            f.Write(Bytes(121, 10), 0, 10);
        }
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        string problem = Same(before, d);
        if (problem != null) return problem;
        // The same, and the handle stays open over the rollback: nothing has sent the new data to the disk yet.
        t = Begin();
        using (var f = new FileStream(Open(name, OpenExisting, t), FileAccess.ReadWrite, 1))
        {
            var b = new byte[4096];
            f.Read(b, 0, b.Length);
            f.Position = 20000;
            f.Write(Bytes(122, 3000), 0, 3000);
            Need(RollbackTransaction(t), "rollback");
            CloseHandle(t);
            // NTFS closes the handle to the program at the rollback. A driver that leaves it open must show the old data.
            try
            {
                f.Position = 20000;
                f.Read(b, 0, 3000);
                if (Convert.ToBase64String(b, 0, 3000) == Convert.ToBase64String(Bytes(122, 3000))) return "the handle still reads the cancelled data";
            }
            catch (IOException) { }
        }
        return Same(before, d);
    }

    /// The handle that asked for the delete closes after its transaction was cancelled.
    static string DeleteOnCloseRollback(string d)
    {
        string before = State(d, true);
        IntPtr t = Begin();
        SafeFileHandle h = Open(Path.Combine(d, "delete.txt"), OpenExisting, t, Read | 0x10000, DeleteOnClose);
        Need(!h.IsInvalid, "open with delete on close");
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        h.Dispose();
        return Same(before, d);
    }

    /// A reader keeps the file open from before the delete until after the end of the transaction.
    static string DeleteWhileRead(string d)
    {
        string before = State(d, true);
        string kept = Path.Combine(d, "delete.txt"), gone = Path.Combine(d, "again.txt");
        IntPtr t = Begin();
        using (SafeFileHandle reader = CreateFile(kept, Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            Need(!reader.IsInvalid, "open to read");
            Need(DeleteFileTransacted(kept, t), "delete");
            // The older kind of delete, which waits for the last handle to close.
            using (SafeFileHandle h = Open(Path.Combine(d, "tiny.txt"), OpenExisting, t, 0x10000, 0))
            using (SafeFileHandle reader2 = CreateFile(Path.Combine(d, "tiny.txt"), Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
            {
                int yes = 1;
                Need(!h.IsInvalid && !reader2.IsInvalid, "open tiny.txt");
                Need(SetFileInformationByHandle(h, 4, ref yes, 4), "mark for delete");
                h.Dispose();
                Need(RollbackTransaction(t), "rollback");
                CloseHandle(t);
            }
        }
        string problem = Same(before, d);
        if (problem != null) return problem;

        t = Begin();
        using (SafeFileHandle reader = CreateFile(gone, Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            Need(!reader.IsInvalid, "open to read");
            Need(DeleteFileTransacted(gone, t), "delete");
            Need(CommitTransaction(t), "commit");
            CloseHandle(t);
        }
        return File.Exists(gone) ? "a file deleted in a committed transaction is still there" : null;
    }

    /// A reader has two files open while a transaction changes them and is cancelled.
    static string RollbackWhileRead(string d)
    {
        string before = State(d, true);
        string a = Path.Combine(d, "append.txt"), b = Path.Combine(d, "from.txt");
        byte[] old = File.ReadAllBytes(a);
        using (var ra = new FileStream(CreateFile(a, Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero), FileAccess.Read, 1))
        using (var rb = new FileStream(CreateFile(b, Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero), FileAccess.Read, 1))
        {
            var first = new byte[100];
            ra.Read(first, 0, 100);
            IntPtr t = Begin();
            WriteAt(a, t, OpenExisting, 0, Bytes(122, 50000), 20000);
            Need(Move(b, Path.Combine(d, "elsewhere.txt"), 0, t), "rename an open file");
            Need(RollbackTransaction(t), "rollback");
            CloseHandle(t);
            var now = new byte[old.Length + 10];
            ra.Position = 0;
            int n = ra.Read(now, 0, now.Length);
            if (n != old.Length) return "the reader sees " + n + " bytes after the rollback, not " + old.Length;
            for (int i = 0; i < n; i++) if (now[i] != old[i]) return "the reader sees other content after the rollback, from byte " + i;
        }
        return Same(before, d);
    }

    /// Windows lets one side write a file: a transaction, or the programs outside of it.
    static string OtherPrograms(string d)
    {
        string before = State(d, true);
        string held = Path.Combine(d, "append.txt"), changed = Path.Combine(d, "overwrite.txt");
        IntPtr t = Begin();
        string problem = null;
        using (SafeFileHandle writer = CreateFile(held, Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            Need(!writer.IsInvalid, "open to write");
            using (SafeFileHandle h = Open(held, OpenExisting, t))
            {
                Notes.Add("NOTE  a second writer, inside a transaction: error " + (h.IsInvalid ? Marshal.GetLastWin32Error() : 0));
                if (!h.IsInvalid) problem = "a transaction opened a file for writing that another program has open for writing";
            }
        }
        WriteAt(changed, t, OpenExisting, 0, Bytes(123, 100), -1);
        using (SafeFileHandle h = CreateFile(changed, Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            Notes.Add("NOTE  a second writer, outside the transaction: error " + (h.IsInvalid ? Marshal.GetLastWin32Error() : 0));
            if (!h.IsInvalid) problem = problem ?? "another program opened a file for writing that a transaction has changed";
        }
        if (MoveFileEx(Path.Combine(d, "from.txt"), changed, 1)) problem = problem ?? "another program renamed a file over one that a transaction has changed";
        if (DeleteFile(changed)) problem = problem ?? "another program deleted a file that a transaction has changed";
        // A program that has the file open for writing since before the transaction. Either the
        // transaction can't change the file, or the program can't write it any more.
        using (var f = new FileStream(CreateFile(Path.Combine(d, "flags.txt"), Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero), FileAccess.ReadWrite, 1))
        {
            f.Read(new byte[30000], 0, 30000);
            if (Flags(Path.Combine(d, "flags.txt"), 0x22, t))
            {
                bool wrote = true;
                try { f.Position = 20; f.Write(Bytes(129, 10), 0, 10); } catch (IOException) { wrote = false; }
                if (wrote) problem = problem ?? "another program wrote to a file that a transaction has changed";
            }
            else Notes.Add("NOTE  a transaction changes a file that another program has open for writing: error " + Marshal.GetLastWin32Error());
        }
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        return problem ?? Same(before, d);
    }

    /// A file can have more streams than its data. An overwrite takes them away.
    static string Streams(string d)
    {
        string name = Path.Combine(d, "overwrite.txt"), stream = name + ":extra";
        if (!Xattr(name, "trusted.lab")) return "SKIP Windows 26300 stops with error 0x34 when its NTFS driver does this";
        byte[] data = Bytes(124, 3000);
        using (var f = new FileStream(CreateFile(stream, Read | Write, ShareAll, IntPtr.Zero, CreateNew, 0, IntPtr.Zero), FileAccess.ReadWrite))
            f.Write(data, 0, data.Length);
        string before = State(d, true);
        IntPtr t = Begin();
        using (SafeFileHandle h = Open(name, CreateAlways, t))
            if (!h.IsInvalid) using (var f = new FileStream(h, FileAccess.ReadWrite)) f.Write(Bytes(125, 10), 0, 10);
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        using (SafeFileHandle h = CreateFile(stream, Read, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            if (h.IsInvalid) return "the stream is gone after the rollback";
            var now = new byte[data.Length + 1];
            using (var f = new FileStream(h, FileAccess.Read))
            {
                int n = f.Read(now, 0, now.Length);
                if (n != data.Length) return "the stream has " + n + " bytes after the rollback, not " + data.Length;
                for (int i = 0; i < n; i++) if (now[i] != data[i]) return "the stream has other content after the rollback";
            }
        }
        return Same(before, d);
    }

    /// NTFS takes no extended attribute inside a transaction. The btrfs driver does, so it must undo them.
    static string Attributes(string d)
    {
        string before = State(d, true), none = Path.Combine(d, "tiny.txt"), has = Path.Combine(d, "linked.txt");
        IntPtr t = Begin();
        int status = SetEa(none, t, "LAB", Bytes(115, 30));
        if (status != 0)
        {
            RollbackTransaction(t);
            CloseHandle(t);
            return "SKIP this file system takes no extended attribute in a transaction: status " + status.ToString("x");
        }
        Need(SetEa(has, t, "LAB", Bytes(116, 90)) == 0, "change an extended attribute");
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        string problem = Same(before, d);
        if (problem != null) return problem;
        t = Begin();
        Need(SetEa(none, t, "LAB", Bytes(115, 30)) == 0, "set an extended attribute");
        Need(CommitTransaction(t), "commit");
        CloseHandle(t);
        Need(SetEa(has, IntPtr.Zero, "LAB", Bytes(115, 30)) == 0, "set an extended attribute without a transaction");
        return Ea(none) == Ea(has) ? null : "the commit did not keep the extended attribute";
    }

    /// A test build of the btrfs driver gives up on a transaction that creates a file of this name.
    static string FailedCommit(string d)
    {
        string before = State(d, true);
        IntPtr t = Begin();
        WriteAt(Path.Combine(d, "append.txt"), t, OpenExisting, -1, Bytes(126, 500), -1);
        Need(Delete(Path.Combine(d, "delete.txt"), t), "delete");
        using (SafeFileHandle h = Open(Path.Combine(d, "txf-test-fail"), CreateNew, t)) { }
        bool committed = CommitTransaction(t);
        int error = Marshal.GetLastWin32Error();
        CloseHandle(t);
        if (committed) return File.Exists(Path.Combine(d, "txf-test-fail")) ? "SKIP this driver has no test switch" : "the commit was confirmed, and its changes are gone";
        Notes.Add("NOTE  the commit of a failed transaction gave error " + error);
        return Same(before, d);
    }

    static bool Control(string name, uint code, byte[] input)
    {
        using (SafeFileHandle h = CreateFile(name, Read | Write, ShareAll, IntPtr.Zero, OpenExisting, Backup, IntPtr.Zero))
        {
            IoStatus io;
            return !h.IsInvalid && NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, input, input.Length, IntPtr.Zero, 0) == 0;
        }
    }

    static bool Xattr(string file, string name)
    {
        var b = new byte[4 + name.Length + 1];
        b[0] = (byte)name.Length;
        b[2] = 1;
        Encoding.ASCII.GetBytes(name).CopyTo(b, 4);
        b[4 + name.Length] = (byte)'x';
        return Control(file, SetXattr, b);
    }

    /// The btrfs driver runs the notes in \$Txf at the next start. So no program may put any there.
    static string UndoFolders(string d)
    {
        string file = Path.Combine(d, "tiny.txt"), folder = Path.Combine(d, "empty"), sub = Path.Combine(d, "subvolume");
        if (!Xattr(file, "trusted.lab")) return "SKIP not a btrfs disk";
        if (Xattr(folder, "trusted.txf.00000001")) return "a program wrote an undo note";

        // A subvolume of its own, where no transaction has made \$Txf yet.
        var name = Encoding.Unicode.GetBytes("subvolume");
        var b = new byte[10 + name.Length];
        b[8] = (byte)name.Length;
        name.CopyTo(b, 10);
        Need(Control(d, CreateSubvol, b), "create a subvolume");
        foreach (string taken in new[] { "$Txf", "$TXF" })
        {
            if (CreateDirectory(Path.Combine(sub, taken), IntPtr.Zero)) return "a program made a folder " + taken;
            using (SafeFileHandle h = CreateFile(Path.Combine(sub, taken), Read | Write, ShareAll, IntPtr.Zero, CreateNew, 0, IntPtr.Zero))
                if (!h.IsInvalid) return "a program made a file " + taken;
            if (MoveFileEx(folder, Path.Combine(sub, taken), 0)) return "a program renamed a folder to " + taken;
        }

        // A transaction there makes the real one.
        string plain = Path.Combine(sub, "plain.txt"), inside = Path.Combine(sub, "folder");
        File.WriteAllBytes(plain, Bytes(128, 100));
        Directory.CreateDirectory(inside);
        IntPtr t = Begin();
        WriteAt(Path.Combine(sub, "new.txt"), t, CreateNew, 0, Bytes(127, 100), -1);
        string undo = Path.Combine(sub, "$Txf");
        string problem = null;
        if (!Directory.Exists(undo)) problem = "the transaction made no undo folder";
        else if (CreateDirectory(Path.Combine(undo, "0000000000000001"), IntPtr.Zero)) problem = "a program made a folder in the undo folder";
        else if (MoveFileEx(inside, Path.Combine(undo, "0000000000000002"), 0)) problem = "a program moved a folder into the undo folder";
        else if (CreateHardLink(Path.Combine(undo, "link"), plain, IntPtr.Zero)) problem = "a program made a hard link in the undo folder";
        else if (MoveFileEx(undo, Path.Combine(sub, "mine"), 0)) problem = "a program renamed the undo folder";
        else if (Array.IndexOf(Directory.GetFileSystemEntries(sub), undo) >= 0) problem = "the undo folder shows in the list of its folder";
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        if (problem == null && File.Exists(Path.Combine(sub, "new.txt"))) problem = "the rollback in the subvolume left the new file";
        return problem;
    }
}
