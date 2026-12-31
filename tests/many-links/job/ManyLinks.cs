using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

// The names of a file in one folder share one item of at most 16258 bytes, 10 bytes and the name for each. After
// original.jpg, 438 names such as "holiday photo copy 0001.jpg" fit. Later ones go into items of their own.
public static class ManyLinks
{
    const int Fit = 438;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateHardLink(string name, string file, IntPtr sa);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool GetFileInformationByHandle(SafeFileHandle h, uint[] info);

    static string log;

    // Each line reaches the disk of the results at once, as Windows may stop answering.
    static void Check(string what, string got, string wanted)
    {
        string line = got == wanted ? "PASS " + what : "FAIL " + what + ": " + got + ", not " + wanted;
        using (var file = new FileStream(log, FileMode.Append))
        using (var text = new StreamWriter(file))
        {
            text.WriteLine(line);
            text.Flush();
            file.Flush(true);
        }
    }

    static string Copy(int i) { return "holiday photo copy " + i.ToString("0000") + ".jpg"; }

    static void Link(string dir, string name)
    {
        if (!CreateHardLink(dir + name, dir + "original.jpg", IntPtr.Zero)) throw new Win32Exception();
    }

    static string NewFolder(string dir)
    {
        Directory.CreateDirectory(dir);
        File.WriteAllText(dir + "original.jpg", "a photo");
        return dir;
    }

    static void Letters(string dir, int count)
    {
        Directory.CreateDirectory(dir);
        for (int i = 0; i < count; i++) File.WriteAllText(dir + @"\" + i + ".txt", "letter " + i);
    }

    static void Save(string when)
    {
        var save = Task.Run(() =>
        {
            using (var h = CreateFile(@"\\.\C:", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero))
                return !h.IsInvalid && FlushFileBuffers(h) ? 0 : Marshal.GetLastWin32Error();
        });
        bool ended = save.Wait(TimeSpan.FromSeconds(90));
        Check("the disk saves " + when, ended ? "error " + save.Result : "no answer in 90 seconds", "error 0");
        if (!ended) throw new TimeoutException("the save " + when + " never ends");
    }

    static void LooksRight(string dir, IEnumerable<string> names, string when)
    {
        var wanted = new HashSet<string>(names) { "original.jpg" };
        var there = Directory.GetFiles(dir).Select(Path.GetFileName).ToArray();
        int whole = there.Count(name => { try { return wanted.Contains(name) && File.ReadAllText(dir + name) == "a photo"; } catch (IOException) { return false; } });
        Check(dir + " has its links " + when, whole + " good of " + there.Length, wanted.Count + " good of " + wanted.Count);
        var info = new uint[13];
        using (var h = CreateFile(dir + "original.jpg", 0x80, 7, IntPtr.Zero, 3, 0, IntPtr.Zero)) GetFileInformationByHandle(h, info);
        Check(dir + " counts its links " + when, info[10].ToString(), wanted.Count.ToString());
    }

    static void HasLetters(string dir, int count, string when)
    {
        int whole = Enumerable.Range(0, count).Count(i => { try { return File.ReadAllText(dir + @"\" + i + ".txt") == "letter " + i; } catch (IOException) { return false; } });
        Check(dir + " has its files " + when, whole + " files", count + " files");
    }

    static IEnumerable<string> Changed()
    {
        return Enumerable.Range(1, 900).Where(i => i > 600 || i % 2 == 0).Select(i => i % 10 == 0 ? "renamed copy " + i + ".jpg" : Copy(i)).Concat(new[] { "one more.jpg" });
    }

    public static void Start(int start, string root, string results)
    {
        log = results;
        string one = root + @"\one\", many = root + @"\many\";
        if (start == 1)
        {
            NewFolder(one);
            for (int i = 1; i <= Fit; i++) Link(one, Copy(i));
            Save("with a full item");
            Letters(root + @"\letters", 300);
            Letters(root + @"\trip", 50);
            Link(one, Copy(Fit + 1));
            Save("with one link more");
            // Such a link can also be missing in the index only. Windows still shows it then, and btrfs check finds it.
            for (int i = 1; i <= 5; i++)
            {
                string again = NewFolder(root + @"\again-" + i + @"\");
                for (int j = 1; j <= Fit; j++) Link(again, Copy(j));
                Save("with full item " + i);
                Link(again, Copy(Fit + 1));
                Save("with one link more in it");
            }
        }
        if (start == 2)
        {
            LooksRight(one, Enumerable.Range(1, Fit + 1).Select(Copy), "after a restart");
            HasLetters(root + @"\letters", 300, "after a restart");
            HasLetters(root + @"\trip", 50, "after a restart");

            NewFolder(many);
            for (int i = 1; i <= 600; i++) Link(many, Copy(i));
            Letters(root + @"\with-many", 50);
            Save("with 600 links at once");

            for (int i = 1; i <= 600; i += 2) File.Delete(many + Copy(i));
            for (int i = 601; i <= 900; i++) Link(many, Copy(i));
            for (int i = 10; i <= 900; i += 10) File.Move(many + Copy(i), many + "renamed copy " + i + ".jpg");
            for (int i = 2; i <= 900; i += 100) { File.Delete(many + Copy(i)); Link(many, Copy(i)); }
            Link(many, "one more.jpg");
            Letters(root + @"\with-changes", 50);
            Save("with hundreds of links added, removed and renamed at once");
            LooksRight(many, Changed(), "after the save");
        }
        if (start == 3)
        {
            LooksRight(many, Changed(), "after a restart");
            HasLetters(root + @"\with-many", 50, "after a restart");
            HasLetters(root + @"\with-changes", 50, "after a restart");
            Save("in the last start");
            Check("all three starts", "", "");
        }
    }
}
