using System;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

// The links of a file: 61 names of 255 bytes fill the item of one folder. Later links go into items by hash, and that
// hash starts from the folder's number. A link takes 18 bytes more than its name there, so 30 names of 255 bytes and 29
// of 254 fit. Two lengths, because the folder's own item has a hash and a limit too.
public static partial class SameHash
{
    const uint LinkHash = 0x55aa55aa;
    [DllImport("kernel32", SetLastError = true)]
    static extern bool GetFileInformationByHandle(SafeFileHandle h, uint[] info);

    static uint Number(string path, int field)
    {
        var info = new uint[13];
        using (var h = CreateFile(path, 0x80, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero))
            if (h.IsInvalid || !GetFileInformationByHandle(h, info)) throw new Win32Exception();
        return info[field];
    }

    static string Filler(int i) { return ("filler " + i + " ").PadRight(255, 'q'); }

    static string[] LinkNames(string dir)
    {
        uint seed = Number(dir, 12);
        return Names("k", 255, 30, seed, LinkHash).Concat(Names("k", 254, 40, seed, LinkHash)).ToArray();
    }
    static int Link(string name, string file) { return Error(CreateHardLink(name, file, IntPtr.Zero)); }
    static int Move(string from, string to) { return Error(MoveFileEx(from, to, 0)); }

    static void FillLinks(string root)
    {
        const int fit = 59;
        string dir = Folder(root, "links"), other = Folder(root, "links-2"), file = dir + "f";
        Write(file, Content("x", 300));
        for (int i = 0; i < 61; i++) if (Link(dir + Filler(i), file) != 0) throw new Win32Exception();
        Save(root, "with a full item of links");
        string[] names = LinkNames(dir), others = LinkNames(other);
        int error = 0, made = 0;
        while (made < fit && error == 0) { error = Link(dir + names[made], file); if (error == 0) made++; }
        Check("links with one hash fit, " + fit, made, fit);
        Save(root, "with " + fit + " links of one hash");
        Check("no link too many", Link(dir + names[fit], file), Limit);
        Check("no link too many from another folder", Link(other + others[0], file), Limit);
        Check("no rename of a link into the hash", Move(dir + Filler(0), dir + names[fit]), Limit);
        Check("a link with another hash", Link(other + "free", file), 0);
        Check("no move of a link into the hash", Move(other + "free", dir + names[fit]), Limit);
        Check("the refused links are still there", Holds(dir + Filler(0), Content("x", 300)) && Holds(other + "free", Content("x", 300)) ? 0 : 1, 0);
        Save(root, "after the refused links");
        Check("a rename inside the hash", Move(dir + names[58], dir + names[fit]), 0);
        Save(root, "after a rename inside the hash");
        DeleteFile(dir + names[57]);
        Check("a link in the place of a deleted one", Link(dir + names[60], file), 0);
        Save(root, "after a delete and a link");
        Check("a rename out of the hash", Move(dir + names[56], dir + "out"), 0);
        Check("a link in the place of a renamed one", Link(dir + names[61], file), 0);
        Check("the hash is full again", Link(dir + names[62], file), Limit);
        Check("a move out of the hash", Move(dir + names[55], other + "moved"), 0);
        Check("a link in the place of a moved one", Move(dir + "out", dir + names[63]), 0);
        Check("the hash is full once more", Link(dir + names[62], file), Limit);
        Save(root, "after the renames and moves of links");
        IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
        Check("a delete of a link in a transaction", Error(DeleteFileTransacted(dir + names[0], t)), 0);
        Check("no other program takes the link's place", Link(dir + names[62], file), 6800); // ERROR_TRANSACTIONAL_CONFLICT
        RollbackTransaction(t);
        CloseHandle(t);
        Check("the deleted link is back", Holds(dir + names[0], Content("x", 300)) ? 0 : 1, 0);
        Save(root, "after a cancelled delete of a link");
    }

    static void LookAtLinks(string root)
    {
        string dir = @"\\?\" + root + @"\hash-links\", other = @"\\?\" + root + @"\hash-links-2\";
        var all = Directory.GetFiles(dir).Concat(Directory.GetFiles(other)).ToArray();
        Check("the links after a restart", all.Count(f => Holds(f, Content("x", 300))), 123);
        Check("the file counts them", (int)Number(dir + "f", 10), 123);
    }
}
