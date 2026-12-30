using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

// btrfs keeps the names of a folder that share a hash in one item of at most 16258 bytes. A name takes 30 bytes more
// than its length, so 57 names of 255 bytes fit. The streams of a file share such items too, with their content.
public static partial class SameHash
{
    const int Fit = 57, Limit = 665; // ERROR_FILE_SYSTEM_LIMITATION
    const int StreamSize = 12000;
    const uint NameSeed = 0xfffffffe;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateDirectory(string name, IntPtr sa);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateHardLink(string name, string file, IntPtr sa);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool MoveFileEx(string from, string to, uint flags);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool DeleteFile(string name);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, byte[] buffer, int length, out int written, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool ReadFile(SafeFileHandle h, byte[] buffer, int length, out int read, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle h, int type, byte[] info, int length);
    [DllImport("ktmw32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateTransaction(IntPtr security, IntPtr uow, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32", SetLastError = true)]
    static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool DeleteFileTransacted(string name, IntPtr transaction);
    [DllImport("kernel32")]
    static extern bool CloseHandle(IntPtr h);
    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle h, IntPtr e, IntPtr apc, IntPtr context, IntPtr[] io, uint code, byte[] input, int inputSize, IntPtr output, int outputSize);

    static readonly List<string> lines = new List<string>();

    static void Check(string what, int error, int wanted)
    {
        lines.Add((error == wanted ? "PASS " : "FAIL ") + what + (error == wanted ? "" : ": error " + error + ", not " + wanted));
    }

    static uint Crc(uint crc, string text)
    {
        foreach (byte b in Encoding.UTF8.GetBytes(text))
        {
            crc ^= b;
            for (int i = 0; i < 8; i++) crc = (crc >> 1) ^ ((crc & 1) != 0 ? 0x82f63b78 : 0);
        }
        return crc;
    }

    static string Swap(string text, ulong which)
    {
        var chars = text.ToCharArray();
        for (int i = 0; i < 40; i++) if ((which >> i & 1) != 0) chars[text.Length - 40 + i] = 'c';
        return new string(chars);
    }

    // The hash is linear: each letter that changes flips its own bits of the hash, whatever the others do. So the sets
    // of letters that cancel each other out come from solving equations.
    static string[] Names(string start, int length, int count) { return Names(start, length, count, NameSeed, Crc(NameSeed, start.PadRight(length, 'a'))); }

    static string[] Names(string start, int length, int count, uint seed, uint wanted)
    {
        string text = start.PadRight(length, 'a');
        uint hash = Crc(seed, text), missing = hash ^ wanted;
        var rows = new List<KeyValuePair<uint, ulong>>();
        var nothing = new List<ulong>();
        for (int i = 0; i < 40; i++)
        {
            uint bits = Crc(seed, Swap(text, 1UL << i)) ^ hash;
            ulong which = 1UL << i;
            foreach (var row in rows) if ((bits ^ row.Key) < bits) { bits ^= row.Key; which ^= row.Value; }
            if (bits == 0) { nothing.Add(which); continue; }
            rows.Add(new KeyValuePair<uint, ulong>(bits, which));
            rows.Sort((a, b) => b.Key.CompareTo(a.Key));
        }
        ulong first = 0;
        foreach (var row in rows) if ((missing ^ row.Key) < missing) { missing ^= row.Key; first ^= row.Value; }
        var names = new string[count];
        for (int n = 0; n < count; n++)
        {
            ulong which = first;
            for (int i = 0; i < nothing.Count; i++) if ((n >> i & 1) != 0) which ^= nothing[i];
            names[n] = Swap(text, which);
            if (Crc(seed, names[n]) != wanted) throw new Exception("these names do not share a hash");
        }
        if (names.Distinct().Count() != count) throw new Exception("not enough names");
        return names;
    }

    static byte[] Content(string name, int size)
    {
        var text = Encoding.ASCII.GetBytes(name);
        return Enumerable.Range(0, size).Select(i => text[i % text.Length]).ToArray();
    }

    static int Write(string path, byte[] data)
    {
        int done;
        using (var h = CreateFile(path, 0x40000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero))
            return !h.IsInvalid && WriteFile(h, data, data.Length, out done, IntPtr.Zero) ? 0 : Marshal.GetLastWin32Error();
    }

    static bool Holds(string path, byte[] data)
    {
        var got = new byte[data.Length + 1];
        int length;
        using (var h = CreateFile(path, 0x80000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero))
            return !h.IsInvalid && ReadFile(h, got, got.Length, out length, IntPtr.Zero) && length == data.Length && got.Take(length).SequenceEqual(data);
    }

    static int Error(bool ok) { return ok ? 0 : Marshal.GetLastWin32Error(); }

    static int RenameStream(string path, string name, bool replace = false)
    {
        var text = Encoding.Unicode.GetBytes(":" + name);
        var info = new byte[20 + text.Length + 2];
        info[0] = (byte)(replace ? 1 : 0);
        BitConverter.GetBytes(text.Length).CopyTo(info, 16);
        text.CopyTo(info, 20);
        using (var h = CreateFile(path, 0x00110000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero))
            return h.IsInvalid ? Marshal.GetLastWin32Error() : Error(SetFileInformationByHandle(h, 3, info, info.Length));
    }

    static SafeFileHandle OpenFolder(string path) { return CreateFile(path, 0x1201BF, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero); }

    // A subvolume of btrfs, or a snapshot of one, is a folder with a name like any other. The request ends with the name.
    static int Subvolume(string folder, string name, string source)
    {
        var text = Encoding.Unicode.GetBytes(name);
        var ask = new byte[(source == null ? 10 : 18) + text.Length];
        BitConverter.GetBytes((ushort)text.Length).CopyTo(ask, ask.Length - text.Length - 2);
        text.CopyTo(ask, ask.Length - text.Length);
        using (var from = source == null ? null : OpenFolder(source))
        using (var h = OpenFolder(folder))
        {
            if (from != null) BitConverter.GetBytes(from.DangerousGetHandle().ToInt64()).CopyTo(ask, 0);
            return NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new IntPtr[2], source == null ? 0x2220A9u : 0x2220ADu, ask, ask.Length, IntPtr.Zero, 0);
        }
    }

    static void Save(string root, string when)
    {
        int error;
        using (var h = CreateFile(@"\\.\" + root.Substring(0, 2), 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero))
            error = Error(!h.IsInvalid && FlushFileBuffers(h));
        Check("the disk saves " + when, error, 0);
        string probe = root + @"\probe.txt";
        DeleteFile(probe);
        Check("C: takes a new file " + when, Write(probe, new byte[1]), 0);
    }

    static string Folder(string root, string name)
    {
        string path = @"\\?\" + root + @"\hash-" + name;
        if (!CreateDirectory(path, IntPtr.Zero)) throw new Win32Exception();
        return path + @"\";
    }

    static string FullFolder(string root, string name, string[] names)
    {
        string dir = Folder(root, name);
        for (int i = 0; i < Fit; i++)
        {
            int error = Write(dir + names[i], Content(names[i], 300));
            if (error != 0) { Check(name + ": name " + (i + 1) + " fits", error, 0); break; }
        }
        return dir;
    }

    static string StreamName(int i) { return Names("s", 60, 3)[i]; }

    public static string[] Fill(string root)
    {
        try { Cases(root); }
        catch (Exception e) { lines.Add("FAIL the cases stop here: " + e.Message); }
        return lines.ToArray();
    }

    static void Cases(string root)
    {
        var names = Names("n", 255, 64);
        var text = Content("x", 300);

        string dir = Folder(root, "streams");
        Write(dir + "f", text);
        Check("the first stream fits", Write(dir + "f:" + StreamName(0), Content("0", StreamSize)), 0);
        Check("no second stream with the same hash", Write(dir + "f:" + StreamName(1), Content("1", StreamSize)), Limit);
        Check("another stream fits", Write(dir + "f:other", Content("2", StreamSize)), 0);
        Check("no stream gets a name with the same hash", RenameStream(dir + "f:other", StreamName(2)), Limit);
        Write(dir + "f:empty", new byte[0]);
        Check("a stream takes the name of an empty one", RenameStream(dir + "f:other", "empty", true), 0);
        Save(root, "after the streams");

        dir = FullFolder(root, "create", names);
        Check("no new file in a full folder", Write(dir + names[Fit], text), Limit);
        Check("no new folder in a full folder", Error(CreateDirectory(dir + names[Fit], IntPtr.Zero)), Limit);
        const int limit = unchecked((int)0xC0000427); // STATUS_FILE_SYSTEM_LIMITATION
        Check("no new subvolume in a full folder", Subvolume(dir, names[Fit], null), limit);
        Check("a subvolume elsewhere", Subvolume(root, "hash-source", null), 0);
        Check("no snapshot in a full folder", Subvolume(dir, names[Fit], root + @"\hash-source"), limit);
        Check("another name still fits", Write(dir + "short", text), 0);
        Save(root, "after the new files");

        dir = FullFolder(root, "rename", names);
        Write(dir + "short", text);
        Check("no rename into a full folder's hash", Error(MoveFileEx(dir + "short", dir + names[Fit], 0)), Limit);
        Check("the file of a refused rename is whole", Holds(dir + "short", text) ? 0 : 1, 0);
        Check("a rename from one name of the hash to another", Error(MoveFileEx(dir + names[0], dir + names[Fit], 0)), 0);
        Check("a rename over a name of the hash", Error(MoveFileEx(dir + "short", dir + names[1], 1)), 0);
        Write(root + @"\outside", text);
        Check("no move into a full folder", Error(MoveFileEx(@"\\?\" + root + @"\outside", dir + names[0], 0)), Limit);
        Check("the file of a refused move is whole", Holds(root + @"\outside", text) ? 0 : 1, 0);
        Save(root, "after the renames");

        dir = Folder(root, "link");
        Write(dir + "short", text);
        for (int i = 0; i < Fit; i++) if (!CreateHardLink(dir + names[i], dir + "short", IntPtr.Zero)) { Check("link " + (i + 1) + " fits", Error(false), 0); break; }
        Check("no new link in a full folder", Error(CreateHardLink(dir + names[Fit], dir + "short", IntPtr.Zero)), Limit);
        Save(root, "after the links");

        dir = FullFolder(root, "cancel", names);
        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Check("a delete in a transaction", Error(DeleteFileTransacted(dir + names[0], t)), 0);
        Check("another program takes the place", Write(dir + names[Fit], text), 0);
        RollbackTransaction(t); // the deleted file can't come back: it stays in the folder of the transaction
        CloseHandle(t);
        Save(root, "after a cancelled transaction");

        dir = FullFolder(root, "delete", names);
        Save(root, "with a full folder");
        for (int i = 0; i < 10; i++) DeleteFile(dir + names[i]);
        // The disk still has the deleted names here.
        for (int i = Fit; i < Fit + 5; i++) Check("a new name after a delete, " + i, Write(dir + names[i], Content(names[i], 300)), 0);
        Save(root, "after the deletes");
        FillLinks(root);
    }

    public static string[] Look(string root)
    {
        lines.Clear();
        var names = Names("n", 255, 64);
        string top = @"\\?\" + root + @"\hash-";
        Check("the first stream is whole", Holds(top + @"streams\f:" + StreamName(0), Content("0", StreamSize)) ? 0 : 1, 0);
        Check("the other stream is whole", Holds(top + @"streams\f:empty", Content("2", StreamSize)) ? 0 : 1, 0);
        Check("no file is lost", names.Take(Fit).Count(n => !Holds(top + @"create\" + n, Content(n, 300))), 0);
        LookAtLinks(root);
        Check("no new file after a restart", Write(top + @"create\" + names[Fit], new byte[1]), Limit);
        Save(root, "after the restart");
        return lines.ToArray();
    }
}
