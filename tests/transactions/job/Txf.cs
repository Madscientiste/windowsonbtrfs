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
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileTime(SafeFileHandle handle, IntPtr creation, IntPtr access, ref long write);
    [DllImport("ntdll.dll")]
    static extern int NtFsControlFile(SafeFileHandle handle, IntPtr ev, IntPtr apc, IntPtr context, out IoStatus status, uint code, byte[] input, int inputLength, IntPtr output, int outputLength);
    [DllImport("ntdll.dll")]
    static extern int NtFsControlFile(SafeFileHandle handle, IntPtr ev, IntPtr apc, IntPtr context, out IoStatus status, uint code, byte[] input, int inputLength, byte[] output, int outputLength);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref int data, int length);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref BasicInfo data, int length);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.I1)]
    static extern bool CreateSymbolicLink(string name, string target, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.I1)]
    static extern bool CreateSymbolicLinkTransacted(string name, string target, uint flags, IntPtr transaction);
    [DllImport("ntdll.dll")]
    static extern int RtlAdjustPrivilege(int privilege, bool enable, bool thread, out bool was);
    [DllImport("ntdll.dll")]
    static extern int NtSetEaFile(SafeFileHandle handle, out IoStatus status, byte[] buffer, int length);
    [DllImport("ntdll.dll")]
    static extern int NtQueryEaFile(SafeFileHandle handle, out IoStatus status, byte[] buffer, int length, bool single, IntPtr list, int listLength, IntPtr index, bool restart);

    [StructLayout(LayoutKind.Sequential)]
    struct IoStatus { public IntPtr Status; public IntPtr Information; }
    [StructLayout(LayoutKind.Sequential)]
    struct BasicInfo { public long Creation, Access, LastWrite, Change; public uint Attributes; public uint Pad; }

    const uint Backup = 0x02000000, DeleteOnClose = 0x04000000, OpenLink = 0x00200000;
    const uint SetLink = 0x900a4, GetLink = 0x900a8, DeleteLink = 0x900ac, LinkTag = 0xa000000c; // symbolic links
    const uint SetXattr = 0x22210d, SetInodeInfo = 0x2220b5, CreateSubvol = 0x2220a9; // requests of the btrfs driver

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
        foreach (string name in new[] { "overwrite.txt", "append.txt", "delete.txt", "from.txt", "onto.txt", "linked.txt", "again.txt", "flags.txt", "tiny.txt", "gone.txt", "first.txt" })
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
        // One file with two names, in two folders.
        Directory.CreateDirectory(Path.Combine(d, "names"));
        Need(CreateHardLink(Path.Combine(d, "names", "second.txt"), Path.Combine(d, "first.txt"), IntPtr.Zero), "hard link");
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
        Need(Link(p(@"folder\link.dll"), p("linked.txt"), t), "hard link in another folder");
        WriteAt(p("linked.txt"), t, OpenExisting, 0, Bytes(118, 2000), -1);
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
        DeleteThenChange(d, t);
    }

    /// A file is deleted, and changes after that.
    static void DeleteThenChange(string d, IntPtr t)
    {
        // Through a handle from before the delete.
        string gone = Path.Combine(d, "gone.txt"), first = Path.Combine(d, "first.txt"), second = Path.Combine(d, "names", "second.txt");
        SafeFileHandle h = Open(gone, OpenExisting, t);
        Need(!h.IsInvalid, "open " + gone);
        using (var f = new FileStream(h, FileAccess.ReadWrite, 1))
        {
            Need(Delete(gone, t), "delete a file that is open");
            f.Write(Bytes(119, 5000), 0, 5000);
        }
        // Through its second name, which goes last.
        Need(Delete(first, t), "delete the first name");
        WriteAt(second, t, OpenExisting, 0, Bytes(120, 5000), -1);
        Need(Delete(second, t), "delete the second name");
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

    /// The changes inside one transaction that never ends, all of them safe on the disk.
    public static void Hold(string d, string letter)
    {
        Change(d, Begin());
        FlushDrive(letter);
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
            new KeyValuePair<string, Func<string, string>>("the undo folders are closed to programs", UndoFolders),
            new KeyValuePair<string, Func<string, string>>("a file deleted, then changed, rollback", DeletedThenChanged),
            new KeyValuePair<string, Func<string, string>>("another program's file in a new folder", ForeignFile),
            new KeyValuePair<string, Func<string, string>>("two transactions, one file", TwoTransactions),
            new KeyValuePair<string, Func<string, string>>("symbolic links", Links),
            new KeyValuePair<string, Func<string, string>>("a delete on close that is dropped", DroppedDelete),
            new KeyValuePair<string, Func<string, string>>("the kept copy of a changed file can be read", KeptCopy),
            new KeyValuePair<string, Func<string, string>>("other programs wait as long as the transaction runs", LongTransaction),
            new KeyValuePair<string, Func<string, string>>("a delete that is taken back", DeleteTakenBack),
            new KeyValuePair<string, Func<string, string>>("a delete with POSIX rules waits like any other", PosixDelete),
            new KeyValuePair<string, Func<string, string>>("a transaction stays in one subvolume", TwoSubvolumes),
            new KeyValuePair<string, Func<string, string>>("a volume can't be locked under a transaction", LockedVolume),
            new KeyValuePair<string, Func<string, string>>("a volume dismounted under a transaction", DismountedVolume),
            new KeyValuePair<string, Func<string, string>>("requests that can't be undone", NoUndo),
            new KeyValuePair<string, Func<string, string>>("a rollback that tries a step again", d => Retried(d)),
            new KeyValuePair<string, Func<string, string>>("a rollback that stops", d => Stopped(d, "txf-test-undo-fail")),
            new KeyValuePair<string, Func<string, string>>("a rollback that stops for low memory", d => Stopped(d, "txf-test-undo-nomem")),
            new KeyValuePair<string, Func<string, string>>("a volume dismounted in the middle of a rollback", DismountedInRollback) })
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
        if (!Xattr(name, "btrfs.lab")) return "SKIP Windows 26300 stops with error 0x34 when its NTFS driver does this";
        byte[] data = Bytes(124, 3000);
        using (var f = new FileStream(CreateFile(stream, Read | Write, ShareAll, IntPtr.Zero, CreateNew, 0, IntPtr.Zero), FileAccess.ReadWrite))
        {
            // The btrfs driver sets the file's write time again about a second after a stream was written,
            // with or without a transaction. A write time of -1 asks this handle to leave the time alone.
            long leave = -1;
            Need(SetFileTime(f.SafeFileHandle, IntPtr.Zero, IntPtr.Zero, ref leave), "leave the write time alone");
            f.Write(data, 0, data.Length);
        }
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

    static bool Control(string name, uint code, byte[] input) { return Control(name, code, input, IntPtr.Zero); }
    static bool Control(string name, uint code, byte[] input, IntPtr t)
    {
        using (SafeFileHandle h = Open(name, OpenExisting, t, Read | Write, Backup))
        {
            IoStatus io;
            return !h.IsInvalid && NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, input, input.Length, IntPtr.Zero, 0) == 0;
        }
    }

    static bool Xattr(string file, string name) { return Xattr(file, name, IntPtr.Zero); }
    static bool Xattr(string file, string name, IntPtr t)
    {
        var b = new byte[4 + name.Length + 1];
        b[0] = (byte)name.Length;
        b[2] = 1;
        Encoding.ASCII.GetBytes(name).CopyTo(b, 4);
        b[4 + name.Length] = (byte)'x';
        // These names are for Linux's root, which SeRestorePrivilege stands for.
        bool was;
        RtlAdjustPrivilege(18, true, false, out was);
        try { return Control(file, SetXattr, b, t); } finally { RtlAdjustPrivilege(18, was, false, out was); }
    }

    /// The btrfs driver runs the notes in \$Txf at the next start. So no program may put any there.
    static string UndoFolders(string d)
    {
        string file = Path.Combine(d, "tiny.txt"), folder = Path.Combine(d, "empty"), sub = Path.Combine(d, "subvolume");
        if (!Xattr(file, "btrfs.lab")) return "SKIP not a btrfs disk";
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

    static string DeletedThenChanged(string d)
    {
        string before = State(d, true);
        IntPtr t = Begin();
        DeleteThenChange(d, t);
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        return Same(before, d);
    }

    /// A rollback takes back the new folder of its transaction. Not when another program put a file in it.
    static string ForeignFile(string d)
    {
        string before = State(d, true), folder = Path.Combine(d, "newfolder"), other = Path.Combine(folder, "other.txt");
        IntPtr t = Begin();
        WriteAt(Path.Combine(d, "append.txt"), t, OpenExisting, 0, Bytes(131, 5000), -1);
        Need(MakeFolder(folder, t), "new folder");
        bool put = true;
        try { File.WriteAllBytes(other, Bytes(132, 10)); } catch (IOException) { put = false; }
        WriteAt(Path.Combine(d, "overwrite.txt"), t, CreateAlways, 0, Bytes(133, 100), -1);
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        if (!put)
        {
            Notes.Add("NOTE  another program can't put a file into the new folder of a transaction");
            return Same(before, d);
        }
        if (!File.Exists(other)) return "the rollback took the file of another program";
        File.Delete(other);
        Directory.Delete(folder);
        return Same(before, d);
    }

    /// Two transactions open a file before either changes it. Only the first may change it.
    static string TwoTransactions(string d)
    {
        string before = State(d, true), name = Path.Combine(d, "flags.txt"), problem = null;
        IntPtr t1 = Begin(), t2 = Begin();
        SafeFileHandle a1 = Open(name, OpenExisting, t1, 0x180, 0), a2 = Open(name, OpenExisting, t2, 0x180, 0), d2 = Open(name, OpenExisting, t2, 0x10080, 0);
        try
        {
            Need(!a1.IsInvalid, "open in the first transaction");
            if (a2.IsInvalid || d2.IsInvalid) Notes.Add("NOTE  a second transaction opens a file: error " + Marshal.GetLastWin32Error());
            var info = new BasicInfo { Attributes = 0x21 };
            Need(SetFileInformationByHandle(a1, 0, ref info, 40), "flags in the first transaction");
            info.Attributes = 0x22;
            if (!a2.IsInvalid)
            {
                if (SetFileInformationByHandle(a2, 0, ref info, 40)) problem = "two transactions changed the flags of one file";
                else Notes.Add("NOTE  a second transaction changes a file: error " + Marshal.GetLastWin32Error());
            }
            int yes = 1;
            if (!d2.IsInvalid && SetFileInformationByHandle(d2, 4, ref yes, 4)) problem = problem ?? "a second transaction deleted a file that the first one changed";
        }
        finally
        {
            a1.Dispose();
            a2.Dispose();
            d2.Dispose();
        }
        Need(CommitTransaction(t2), "commit of the second transaction");
        Need(RollbackTransaction(t1), "rollback of the first transaction");
        CloseHandle(t1);
        CloseHandle(t2);
        return problem ?? Same(before, d);
    }

    static bool MakeLink(string name, string target, IntPtr t)
    {
        return t == IntPtr.Zero ? CreateSymbolicLink(name, target, 0) : CreateSymbolicLinkTransacted(name, target, 0, t);
    }

    /// Where a symbolic link points, in the bytes Windows keeps. Empty for a file that is no link.
    static string Target(string name)
    {
        using (SafeFileHandle h = CreateFile(name, 0x80, ShareAll, IntPtr.Zero, OpenExisting, Backup | OpenLink, IntPtr.Zero))
        {
            if (h.IsInvalid) return "?";
            var b = new byte[16384];
            IoStatus io;
            return NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, GetLink, null, 0, b, b.Length) == 0 ? BitConverter.ToString(b, 0, (int)io.Information) : "";
        }
    }

    // Turns a file into a symbolic link, or with a null target a link into a file. Returns the status.
    static int Relink(string name, string target, IntPtr t)
    {
        byte[] path = Encoding.Unicode.GetBytes(target ?? ""), b = new byte[target == null ? 8 : 20 + 2 * path.Length];
        BitConverter.GetBytes(LinkTag).CopyTo(b, 0);
        if (target != null)
        {
            BitConverter.GetBytes((ushort)(12 + 2 * path.Length)).CopyTo(b, 4);
            BitConverter.GetBytes((ushort)path.Length).CopyTo(b, 10);
            BitConverter.GetBytes((ushort)path.Length).CopyTo(b, 12);
            BitConverter.GetBytes((ushort)path.Length).CopyTo(b, 14);
            b[16] = 1; // the target is beside the link
            path.CopyTo(b, 20);
            path.CopyTo(b, 20 + path.Length);
        }
        bool was;
        RtlAdjustPrivilege(35, true, false, out was); // SeCreateSymbolicLinkPrivilege, as mklink switches it on
        using (SafeFileHandle h = Open(name, OpenExisting, t, Read | Write, Backup | OpenLink))
        {
            Need(!h.IsInvalid, "open " + name);
            IoStatus io;
            return NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, target == null ? DeleteLink : SetLink, b, b.Length, IntPtr.Zero, 0);
        }
    }

    /// A symbolic link to a file. A transaction changes it, replaces it, and makes one of a file.
    static string Links(string d)
    {
        string link = Path.Combine(d, "link.txt"), file = Path.Combine(d, "overwrite.txt");
        if (!MakeLink(link, "tiny.txt", IntPtr.Zero)) return "SKIP no symbolic link for this user: error " + Marshal.GetLastWin32Error();
        string before = State(d, true), target = Target(link);
        if (target.Length < 2) return "the new link does not read as a link";
        Func<string, string> same = step =>
        {
            string problem = Same(before, d);
            if (problem == null && Target(link) != target) problem = "the link points somewhere else";
            if (problem == null && Target(file) != "") problem = "the file is still a link";
            return problem == null ? null : "after " + step + ": " + problem;
        };
        Func<IntPtr, string, string> cancel = (transaction, step) =>
        {
            Need(RollbackTransaction(transaction), "rollback");
            CloseHandle(transaction);
            return same(step);
        };

        IntPtr t = Begin();
        Need(Flags(link, 0x22, t), "flags of a link");
        Need(Delete(link, t), "delete a link");
        WriteAt(link, t, CreateNew, 0, Bytes(134, 2000), -1);
        string result = cancel(t, "a file took the name of the link");
        if (result != null) return result;

        t = Begin();
        Need(Delete(link, t), "delete a link");
        Need(MakeLink(link, "append.txt", t), "a link to another file");
        result = cancel(t, "the link got another target");
        if (result != null) return result;

        // NTFS and the btrfs driver want the privilege to make links switched on for this request.
        t = Begin();
        int status = Relink(file, "tiny.txt", t);
        bool able = (uint)status != 0xc0000061;
        if (!able) Notes.Add("NOTE  a file becomes a link through its handle: status " + status.ToString("x"));
        else if (status != 0) { cancel(t, ""); return "a file can't become a link in a transaction: status " + status.ToString("x"); }
        else if (Target(file) == "") { cancel(t, ""); return "the file did not become a link"; }
        result = cancel(t, "a file became a link");
        if (result != null) return result;

        t = Begin();
        status = Relink(link, null, t);
        if (status != 0) { cancel(t, ""); return "a link can't become a file in a transaction: status " + status.ToString("x"); }
        result = cancel(t, "the link became a file");
        if (result != null || !able) return result;

        t = Begin();
        Need(Relink(file, "tiny.txt", t) == 0, "a file becomes a link");
        Need(CommitTransaction(t), "commit");
        CloseHandle(t);
        if (Target(file) == "") return "the commit did not keep the new link";
        return Convert.ToBase64String(File.ReadAllBytes(file)) == Convert.ToBase64String(File.ReadAllBytes(Path.Combine(d, "tiny.txt"))) ? null : "the new link does not lead to its target";
    }

    /// A folder with files can't be deleted, so a delete on close is dropped. Nothing of it may stay.
    static string DroppedDelete(string d)
    {
        string folder = Path.Combine(d, "folder");
        // An open handle keeps what the driver knows about the folder in memory.
        using (SafeFileHandle keep = CreateFile(folder, 0x80, ShareAll, IntPtr.Zero, OpenExisting, Backup, IntPtr.Zero))
        {
            Need(!keep.IsInvalid, "open the folder");
            IntPtr t = Begin();
            using (SafeFileHandle h = Open(folder, OpenExisting, t, 0x10080, Backup | DeleteOnClose))
                if (h.IsInvalid) Notes.Add("NOTE  delete on close for a folder with files, in a transaction: error " + Marshal.GetLastWin32Error());
            Need(CommitTransaction(t), "commit");
            CloseHandle(t);
            if (!Directory.Exists(folder)) return "a folder with files in it was deleted";
            File.Delete(Path.Combine(folder, "inside.txt"));
            File.Delete(Path.Combine(folder, "rename.txt"));
            using (SafeFileHandle h = CreateFile(folder, 0x10080, ShareAll, IntPtr.Zero, OpenExisting, Backup | DeleteOnClose, IntPtr.Zero))
                Need(!h.IsInvalid, "open the empty folder with delete on close");
        }
        return Directory.Exists(folder) ? "a later delete on close, without a transaction, was dropped too" : null;
    }

    /// The undo folder keeps the old content of a changed file. An administrator can read it at once,
    /// also when the file is so new that the driver has not saved it yet. The rollback still works after that.
    static string KeptCopy(string d)
    {
        string before = State(d, true), name = Path.Combine(d, "fresh.txt"), problem = null;
        string old = Convert.ToBase64String(Bytes(151, 30000));
        var folders = new List<string>(UndoList(d));
        bool kept = false;
        File.WriteAllBytes(name, Bytes(151, 30000));
        IntPtr t = Begin();
        WriteAt(name, t, OpenExisting, -1, Bytes(150, 500), -1);
        foreach (string folder in UndoList(d))
        {
            if (folders.Contains(folder)) continue;
            foreach (string file in Directory.GetFiles(folder))
            {
                try { kept |= Convert.ToBase64String(File.ReadAllBytes(file)) == old; }
                catch (IOException x) { problem = "the kept copy can't be read: " + x.Message.Trim(); }
            }
        }
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        if (problem == null && Convert.ToBase64String(File.ReadAllBytes(name)) != old) problem = "the file is not as it was";
        File.Delete(name);
        if (problem == null && !kept)
            return Directory.Exists(Path.Combine(Path.GetPathRoot(d), "$Txf")) ? "the old content is not in the undo folder" : "SKIP no undo folder to look into";
        return problem ?? Same(before, d);
    }

    /// The btrfs driver forgets the files that nobody has open at each save, every 30 seconds.
    /// The files of a transaction stay closed to other programs and to other transactions all the same.
    static string LongTransaction(string d)
    {
        string before = State(d, true), problem = null;
        string changed = Path.Combine(d, "overwrite.txt"), made = Path.Combine(d, "made.txt"), moved = Path.Combine(d, "moved.txt");
        string grown = Path.Combine(d, "append.txt");
        IntPtr t = Begin();
        WriteAt(changed, t, OpenExisting, 0, Bytes(140, 5000), -1);
        WriteAt(made, t, CreateNew, 0, Bytes(141, 100), -1);
        Need(Move(Path.Combine(d, "from.txt"), moved, 0, t), "rename");
        // A file that grows twice is in several pieces on the disk after the save.
        WriteAt(grown, t, OpenExisting, -1, Bytes(142, 9000), -1);
        WriteAt(grown, t, OpenExisting, -1, Bytes(143, 9000), -1);
        FlushDrive(d.Substring(0, 1));
        System.Threading.Thread.Sleep(36000);
        FlushDrive(d.Substring(0, 1));
        foreach (string name in new[] { changed, made, moved })
        {
            using (SafeFileHandle h = CreateFile(name, Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
            {
                if (name == changed) Notes.Add("NOTE  a second writer, 36 seconds later: error " + (h.IsInvalid ? Marshal.GetLastWin32Error() : 0));
                if (!h.IsInvalid) problem = problem ?? "36 seconds later, another program opened " + Path.GetFileName(name) + " for writing";
            }
        }
        if (DeleteFile(changed)) problem = problem ?? "36 seconds later, another program deleted a file that the transaction has changed";
        IntPtr t2 = Begin();
        using (SafeFileHandle h = Open(changed, OpenExisting, t2))
            if (!h.IsInvalid) problem = problem ?? "36 seconds later, a second transaction opened the file for writing";
        Need(CommitTransaction(t2), "commit of the second transaction");
        CloseHandle(t2);
        // The transaction has the grown file open, with new content in the cache, when the rollback
        // puts the old pieces back in place of the forgotten file's.
        var open = new FileStream(Open(grown, OpenExisting, t), FileAccess.ReadWrite);
        open.Write(Bytes(144, 100000), 0, 100000);
        open.Flush();
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        try { open.Dispose(); } catch (IOException) { }
        return problem ?? Same(before, d);
    }

    /// A delete asked through one handle can be taken back while the transaction has the file open.
    /// It happens when the last handle of the transaction closes.
    static string DeleteTakenBack(string d)
    {
        string before = State(d, true), keep = Path.Combine(d, "delete.txt"), gone = Path.Combine(d, "gone.txt");
        int yes = 1, no = 0;
        IntPtr t = Begin();
        SafeFileHandle asks = Open(keep, OpenExisting, t, 0x10080, 0), other = Open(keep, OpenExisting, t, 0x80, 0);
        Need(!asks.IsInvalid && !other.IsInvalid, "open the file twice");
        Need(SetFileInformationByHandle(asks, 4, ref yes, 4), "ask for the delete");
        other.Dispose();
        Need(SetFileInformationByHandle(asks, 4, ref no, 4), "take the delete back");
        asks.Dispose();
        Need(CommitTransaction(t), "commit");
        CloseHandle(t);
        if (!File.Exists(keep)) return "the file is gone, though its delete was taken back";
        string problem = Same(before, d);
        if (problem != null) return problem;
        // The handle that asked closes first. The delete still happens, when the other one closes.
        t = Begin();
        asks = Open(gone, OpenExisting, t, 0x10080, 0);
        other = Open(gone, OpenExisting, t, 0x80, 0);
        Need(!asks.IsInvalid && !other.IsInvalid, "open the second file twice");
        Need(SetFileInformationByHandle(asks, 4, ref yes, 4), "ask for the second delete");
        asks.Dispose();
        other.Dispose();
        Need(CommitTransaction(t), "second commit");
        CloseHandle(t);
        return File.Exists(gone) ? "a delete was lost: the handle that asked for it closed first" : null;
    }

    /// Outside a transaction, a delete with POSIX rules takes the name away at the first close, whoever
    /// closes. Inside one it waits for the transaction's handles like any other delete, so it can be taken back.
    static string PosixDelete(string d)
    {
        string before = State(d, true), keep = Path.Combine(d, "delete.txt"), gone = Path.Combine(d, "gone.txt");
        int posix = 3, no = 0; // 3: delete, with POSIX rules
        IntPtr t = Begin();
        SafeFileHandle reader = Open(keep, OpenExisting, IntPtr.Zero, Read, 0);
        SafeFileHandle asks = Open(keep, OpenExisting, t, 0x10080, 0), other = Open(keep, OpenExisting, t, 0x10080, 0);
        Need(!reader.IsInvalid && !asks.IsInvalid && !other.IsInvalid, "open the file three times");
        if (!SetFileInformationByHandle(asks, 21, ref posix, 4))
        {
            int error = Marshal.GetLastWin32Error();
            reader.Dispose();
            asks.Dispose();
            other.Dispose();
            RollbackTransaction(t);
            CloseHandle(t);
            return "SKIP a delete with POSIX rules is refused inside a transaction: error " + error;
        }
        // Another program closes the file, then the handle that asked.
        reader.Dispose();
        asks.Dispose();
        Need(SetFileInformationByHandle(other, 4, ref no, 4), "take the delete back");
        other.Dispose();
        Need(CommitTransaction(t), "commit");
        CloseHandle(t);
        if (!File.Exists(keep)) return "the file is gone, though its delete was taken back";
        string problem = Same(before, d);
        if (problem != null) return problem;
        // Not taken back: the delete happens when the last handle of the transaction closes, not before.
        t = Begin();
        asks = Open(gone, OpenExisting, t, 0x10080, 0);
        other = Open(gone, OpenExisting, t, 0x80, 0);
        Need(!asks.IsInvalid && !other.IsInvalid, "open the second file twice");
        Need(SetFileInformationByHandle(asks, 21, ref posix, 4), "ask for the second delete");
        asks.Dispose();
        if (Array.IndexOf(Directory.GetFiles(d), gone) < 0) problem = "the name went away while the transaction still had the file open";
        other.Dispose();
        Need(CommitTransaction(t), "second commit");
        CloseHandle(t);
        return problem ?? (File.Exists(gone) ? "a delete with POSIX rules was lost" : null);
    }

    /// The undo folder of a transaction is in one subvolume, and so is all that the transaction changes.
    /// A file of a second subvolume is refused at once. So is its delete, which makes no note before the handles close.
    static string TwoSubvolumes(string d)
    {
        string first = Path.Combine(d, "delete.txt"), sub = Path.Combine(d, "second"), second = Path.Combine(sub, "file.txt");
        if (!Xattr(first, "btrfs.lab")) return "SKIP not a btrfs disk";
        var name = Encoding.Unicode.GetBytes("second");
        var b = new byte[10 + name.Length];
        b[8] = (byte)name.Length;
        name.CopyTo(b, 10);
        Need(Control(d, CreateSubvol, b), "create a subvolume");
        File.WriteAllBytes(second, Bytes(157, 20000));
        string before = State(d, true), problem = null;
        int yes = 1;
        IntPtr t = Begin();
        using (SafeFileHandle one = Open(first, OpenExisting, t, 0x10080, 0), two = Open(second, OpenExisting, t, 0x10080, 0))
        {
            Need(!one.IsInvalid && !two.IsInvalid, "open a file in each subvolume");
            Need(SetFileInformationByHandle(one, 4, ref yes, 4), "ask for a delete in the first subvolume");
            if (SetFileInformationByHandle(two, 4, ref yes, 4)) problem = "a delete in a second subvolume was accepted";
            // An overwrite keeps a copy of the file as soon as it opens it.
            using (SafeFileHandle write = Open(second, CreateAlways, t))
                if (!write.IsInvalid) problem = problem ?? "a file of a second subvolume was overwritten";
        }
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        return problem ?? Same(before, d);
    }

    const uint LockVolume = 0x90018, UnlockVolume = 0x9001c, DismountVolume = 0x90020;

    /// The second btrfs volume that test.sh attaches, as a path like E:\, or null.
    static string DataVolume()
    {
        foreach (DriveInfo drive in DriveInfo.GetDrives())
            if (drive.IsReady && drive.VolumeLabel == "TXFDATA") return drive.Name;
        return null;
    }

    static SafeFileHandle OpenVolume(string volume)
    {
        return CreateFile(@"\\.\" + volume.Substring(0, 2), Read | Write, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero);
    }

    static bool Ask(SafeFileHandle volume, uint code)
    {
        IoStatus io;
        return NtFsControlFile(volume, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out io, code, new byte[0], 0, IntPtr.Zero, 0) == 0;
    }

    // Other programs look into a volume now and then, and a volume with an open file can't be locked.
    static bool LockSoon(string volume)
    {
        for (int i = 0; i < 25; i++)
        {
            using (SafeFileHandle v = OpenVolume(volume))
            {
                if (!v.IsInvalid && Ask(v, LockVolume))
                {
                    Ask(v, UnlockVolume);
                    return true;
                }
            }
            System.Threading.Thread.Sleep(200);
        }
        return false;
    }

    static bool Dismount(string volume)
    {
        using (SafeFileHandle v = OpenVolume(volume))
            return !v.IsInvalid && Ask(v, DismountVolume);
    }

    // test.sh puts three files of this size on the second volume. Windows has not read them, so its
    // cache holds none of them open, and the cases below change nothing that goes through the cache.
    // A volume is only let go, and mounted again at the next open, once no file on it is open.
    // run.ps1 stops the two Windows services that would write a file there in the middle of the test.
    const int SeedSize = 13000;

    static bool Back(string name)
    {
        for (int i = 0; i < 150; i++)
        {
            try { if (new FileInfo(name).Length == SeedSize) return true; }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            System.Threading.Thread.Sleep(200);
        }
        return false;
    }

    /// A program locks a volume to have it for itself, to check or to format it. A transaction that
    /// changed a file still changes the volume when it ends. So it counts as an open file: no lock.
    static string LockedVolume(string d)
    {
        string volume = DataVolume();
        if (volume == null) return "SKIP no second btrfs volume";
        string name = Path.Combine(volume, "lock.txt"), problem = null;
        if (!Back(name)) return "the second volume has no lock.txt";
        if (!LockSoon(volume)) return "the volume can't be locked before the transaction";
        IntPtr t = Begin();
        Need(Delete(name, t), "delete");
        using (SafeFileHandle v = OpenVolume(volume))
        {
            Need(!v.IsInvalid, "open the volume");
            if (Ask(v, LockVolume))
            {
                problem = "the volume was locked under a transaction that has deleted a file";
                Ask(v, UnlockVolume);
            }
        }
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        if (problem == null && !LockSoon(volume)) problem = "the volume can't be locked after the transaction";
        if (problem == null && !Back(name)) problem = "the rollback did not put the file back";
        return problem;
    }

    /// A volume is dismounted while a transaction on it is open, with no file open. Nothing may be
    /// written to it after that. The transaction is taken back when the volume is mounted again,
    /// and a commit is refused.
    static string DismountedVolume(string d)
    {
        string volume = DataVolume();
        if (volume == null) return "SKIP no second btrfs volume";
        string name = Path.Combine(volume, "dismount.txt");
        foreach (bool commit in new[] { false, true })
        {
            if (!Back(name)) return "the second volume has no dismount.txt";
            IntPtr t = Begin();
            Need(Delete(name, t), "delete");
            Need(Dismount(volume), "dismount");
            bool ended = commit ? CommitTransaction(t) : RollbackTransaction(t);
            CloseHandle(t);
            if (commit && ended) return "a commit was confirmed on a volume that was dismounted";
            if (!Back(name)) return "the file is not back after " + (commit ? "the refused commit" : "the rollback");
        }
        return null;
    }

    /// The same in the middle of a rollback. A test build of the btrfs driver needs 800 ms to give
    /// up on the undo of a new file of this name, and the dismount comes in that time.
    static string DismountedInRollback(string d)
    {
        string volume = DataVolume();
        if (volume == null) return "SKIP no second btrfs volume";
        string name = Path.Combine(volume, "during.txt");
        if (!Back(name)) return "the second volume has no during.txt";
        IntPtr t = Begin();
        // Made first, so undone last.
        using (SafeFileHandle h = Open(Path.Combine(volume, "txf-test-undo-nomem"), CreateNew, t)) Need(!h.IsInvalid, "make a file");
        Need(Delete(name, t), "delete");
        bool dismounted = false;
        var other = new System.Threading.Thread(() => { System.Threading.Thread.Sleep(300); dismounted = Dismount(volume); });
        other.Start();
        RollbackTransaction(t);
        CloseHandle(t);
        other.Join();
        if (!dismounted) return "the volume could not be dismounted";
        return Back(name) ? null : "the file is not back";
    }

    /// Two requests of the btrfs driver change a file in a way that a rollback can't put back.
    /// They are refused inside a transaction, and for other programs on a file that a transaction changed.
    static string NoUndo(string d)
    {
        string name = Path.Combine(d, "flags.txt"), problem = null;
        if (!Xattr(name, "btrfs.lab0")) return "SKIP not the btrfs driver";
        string before = State(d, true);
        IntPtr t = Begin();
        if (Xattr(name, "btrfs.lab1", t)) problem = "an attribute of btrfs was set inside a transaction";
        if (Control(name, SetInodeInfo, new byte[128], t)) problem = problem ?? "the btrfs properties of a file were set inside a transaction";
        Need(Flags(name, 0x21, t), "flags");
        if (Xattr(name, "btrfs.lab2")) problem = problem ?? "another program set an attribute of btrfs on a file that a transaction has changed";
        if (Control(name, SetInodeInfo, new byte[128])) problem = problem ?? "another program set the btrfs properties of a file that a transaction has changed";
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        if (!Control(name, SetInodeInfo, new byte[128])) problem = problem ?? "the btrfs properties can't be set after the transaction";
        return problem ?? Same(before, d);
    }

    /// A test build of the btrfs driver fails the undo of a new file of this name twice, like low
    /// memory does, and then lets it work. The rollback has to try again, and to end.
    static string Retried(string d)
    {
        string before = State(d, true);
        IntPtr t = Begin();
        WriteAt(Path.Combine(d, "append.txt"), t, OpenExisting, -1, Bytes(142, 500), -1);
        WriteAt(Path.Combine(d, "txf-test-undo-retry"), t, CreateNew, 0, Bytes(143, 100), -1);
        WriteAt(Path.Combine(d, "overwrite.txt"), t, CreateAlways, 0, Bytes(144, 100), -1);
        Need(RollbackTransaction(t), "rollback");
        CloseHandle(t);
        return Same(before, d);
    }

    /// What the check after a restart needs: one line per stopped rollback.
    public static readonly List<string> Restart = new List<string>();

    static string Line(string state, string name)
    {
        foreach (string line in state.Split('\n')) if (line.StartsWith(name + " ")) return line;
        return "";
    }

    static string[] UndoList(string d)
    {
        string all = Path.Combine(Path.GetPathRoot(d), "$Txf");
        return Directory.Exists(all) ? Directory.GetDirectories(all) : new string[0];
    }

    // The entry that the driver wrote into Windows' system event log for this undo folder.
    static EventLogEntry Event(string folder, DateTime since)
    {
        for (int wait = 0; wait < 30; wait++)
        {
            using (var log = new EventLog("System"))
            {
                for (int i = log.Entries.Count - 1; i >= 0; i--)
                {
                    EventLogEntry e = log.Entries[i];
                    if (e.TimeGenerated < since) break;
                    if ((e.InstanceId & 0xffff) != 1000) continue;
                    foreach (string text in e.ReplacementStrings) if (text.Contains(folder)) return e;
                }
            }
            System.Threading.Thread.Sleep(500);
        }
        return null;
    }

    /// A test build of the btrfs driver can't undo a new file of this name, so the rollback stops there.
    /// The steps after it in time are undone, the ones before it stay, and so does the undo folder.
    static string Stopped(string d, string name)
    {
        string before = State(d, true), early = "append.txt";
        var folders = new List<string>(UndoList(d));
        DateTime start = DateTime.Now.AddSeconds(-5);
        byte[] old = File.ReadAllBytes(Path.Combine(d, early));
        IntPtr t = Begin();
        WriteAt(Path.Combine(d, early), t, OpenExisting, -1, Bytes(135, 500), -1);
        WriteAt(Path.Combine(d, name), t, CreateNew, 0, Bytes(136, 100), -1);
        WriteAt(Path.Combine(d, "overwrite.txt"), t, CreateAlways, 0, Bytes(137, 100), -1);
        Need(Delete(Path.Combine(d, "delete.txt"), t), "delete");
        RollbackTransaction(t);
        CloseHandle(t);
        string after = State(d, true);
        if (after == before) return "SKIP this driver has no test switch";
        if (!File.Exists(Path.Combine(d, name))) return "the file that can't be undone is gone";
        foreach (string late in new[] { "overwrite.txt", "delete.txt" })
            if (Line(after, late) != Line(before, late)) return late + " was changed after the step that failed, and is not as it was";
        if (Line(after, early) == Line(before, early)) return early + " was changed before the step that failed, and was undone all the same";
        string left = null;
        foreach (string folder in UndoList(d)) if (!folders.Contains(folder)) left = left == null ? folder : "?";
        if (left == null || left == "?") return "the stopped rollback did not leave one undo folder";
        // The old content is still in the undo folder, for an administrator to take.
        bool kept = false;
        foreach (string file in Directory.GetFiles(left)) kept |= Convert.ToBase64String(File.ReadAllBytes(file)) == Convert.ToBase64String(old);
        if (!kept) return "the old content of " + early + " is not in the undo folder";
        EventLogEntry e = Event(left.Substring(2), start);
        if (e == null) return "Windows' event log has nothing about " + left;
        if (e.Source != "btrfs" || e.EntryType != EventLogEntryType.Error) return "the event is " + e.EntryType + " from " + e.Source;
        // The transaction is over, so programs work on its files again. The next start must not
        // undo that work: it would, if it tried the rollback once more.
        foreach (string file in new[] { early, name })
        {
            try { WriteAt(Path.Combine(d, file), IntPtr.Zero, OpenExisting, 0, Bytes(145, file == early ? 30000 : 2000), -1); }
            catch (IOException x) { return "a program can't write " + file + " after the rollback stopped: " + x.Message.Trim(); }
        }
        File.WriteAllText(d + ".state", State(d, true));
        Restart.Add(name + "|" + left + "|" + d);
        return null;
    }

    /// After a restart. A rollback that stopped is not tried again, whatever stopped it: the files
    /// have newer content by now. An administrator can remove its undo folder.
    public static string AfterRestart(string root)
    {
        var results = new List<string>();
        string[] lines = File.ReadAllLines(Path.Combine(root, "restart.txt"));
        var stopped = new List<string>();
        foreach (string line in lines) stopped.Add(line.Split('|')[1]);
        foreach (string line in lines)
        {
            string[] part = line.Split('|');
            string undo = part[1], d = part[2], problem = null;
            string name = "after a restart: a rollback that stopped" + (part[0].EndsWith("nomem") ? " for low memory" : "") + " is left alone, and an administrator clears it";
            try
            {
                string state = State(d, true), want = File.ReadAllText(d + ".state");
                if (state != want) problem = "the work done after the rollback stopped is lost" + Compare("", want, state).Substring(6);
                else if (!Directory.Exists(undo)) problem = "the undo folder is gone";
                else
                {
                    // The undo folder of a transaction that still runs stays closed, to administrators too.
                    IntPtr t = Begin();
                    WriteAt(Path.Combine(d, "tiny.txt"), t, OpenExisting, 0, Bytes(138, 10), -1);
                    foreach (string live in UndoList(d))
                    {
                        if (stopped.Contains(live)) continue;
                        Process.Start(new ProcessStartInfo("cmd.exe", "/c rd /s /q \"" + live + "\"") { UseShellExecute = false }).WaitForExit();
                        if (Directory.GetFiles(live).Length == 0) problem = "an administrator emptied the undo folder of a running transaction";
                    }
                    Need(RollbackTransaction(t), "rollback");
                    CloseHandle(t);
                    Process.Start(new ProcessStartInfo("cmd.exe", "/c rd /s /q \"" + undo + "\"") { UseShellExecute = false }).WaitForExit();
                    if (problem == null && Directory.Exists(undo)) problem = "rd /s /q did not remove " + undo;
                    if (problem == null && State(d, true) != want) problem = "the files changed when the undo folder was removed";
                }
            }
            catch (Exception e)
            {
                problem = e.Message;
                CancelAll();
            }
            results.Add(problem == null ? "PASS  " + name : "FAIL  " + name + ": " + problem);
        }
        return string.Join("\r\n", results);
    }
}
