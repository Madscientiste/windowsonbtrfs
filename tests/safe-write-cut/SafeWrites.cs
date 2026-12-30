using System;
using System.Collections.Generic;
using System.IO;
using System.Security.Cryptography;
using System.Threading;

// Three programs overwrite parts of their own file, and say so once Windows calls the part safe.
// The place of each write follows from its number, so the check knows what has to be where.
public class SafeWrites {
    class Target {
        public string Name;
        public int Size, Count;
        public FileOptions Options;
        public bool Flush;
        public string Path { get { return Folder + "\\" + Name + ".bin"; } }
        public int Place(long n) { return (int)((ulong)(n * 2654435761L % 4294967291L) % (ulong)Count); }
    }

    static readonly Target[] targets = {
        new Target { Name = "direct", Size = 4096, Count = 16384, Options = FileOptions.WriteThrough | (FileOptions)0x20000000, Flush = false },
        new Target { Name = "flushed", Size = 1000, Count = 20000, Options = FileOptions.None, Flush = true },
        new Target { Name = "small", Size = 1500, Count = 1, Options = FileOptions.None, Flush = true },
    };

    public static string Folder;
    public static TextWriter Out = Console.Out;
    /// What goes before "START direct 1000", the first write, and "ACK direct 1234", the last one that is safe.
    public static string Before = "SAFE ";

    static void Say(string s) { lock (Out) Out.WriteLine(s); }

    static byte[] Part(int size, long n) {
        byte[] b = new byte[size];
        new Random((int)n).NextBytes(b);
        BitConverter.GetBytes(n).CopyTo(b, 0);
        using (var md5 = MD5.Create()) md5.ComputeHash(b, 24, size - 24).CopyTo(b, 8);
        return b;
    }

    public static void Make() {
        foreach (var t in targets)
            using (var f = new FileStream(t.Path, FileMode.Create)) {
                for (int i = 0; i < t.Count; i++) f.Write(Part(t.Size, 0), 0, t.Size);
                f.Flush(true);
            }
    }

    /// Turns the START and ACK lines into "direct 1000 1234".
    public static string[] Ranges(string[] said) {
        var ranges = new List<string>();
        foreach (var t in targets) {
            string from = null, to = null;
            foreach (string line in said) {
                string[] w = line.Split(' ');
                if (w[1] != t.Name) continue;
                if (w[0] == "ACK") { to = w[2]; continue; }
                if (to != null) ranges.Add(t.Name + " " + from + " " + to);
                from = w[2];
                to = null;
            }
            if (to != null) ranges.Add(t.Name + " " + from + " " + to);
        }
        return ranges.ToArray();
    }

    /// Each line of `safe` says: file, first number, last number that was safe.
    public static List<string> Check(string[] safe) {
        var said = new List<string>();
        foreach (var t in targets) Check(t, safe, said);
        return said;
    }

    static long Check(Target t, string[] safe, List<string> said) {
        long[] want = new long[t.Count];
        long last = 0;
        int bad = 0, wanted = 0;
        foreach (string line in safe) {
            string[] w = line.Split(' ');
            if (w[0] != t.Name) continue;
            for (long n = long.Parse(w[1]); n <= long.Parse(w[2]); n++) want[t.Place(n)] = n;
        }
        foreach (long n in want) if (n != 0) wanted++;
        using (var md5 = MD5.Create())
        using (var f = File.OpenRead(t.Path)) {
            byte[] b = new byte[t.Size];
            for (int i = 0; i < t.Count; i++) {
                int got = f.Read(b, 0, t.Size);
                long n = BitConverter.ToInt64(b, 0);
                byte[] hash = md5.ComputeHash(b, 24, t.Size - 24);
                bool whole = got == t.Size;
                for (int j = 0; j < 16; j++) whole &= hash[j] == b[8 + j];
                if (!whole || n < want[i] || (n != 0 && t.Place(n) != i)) {
                    if (bad++ < 5) said.Add("FAIL " + t.Name + " part " + i + ": has " + n + ", wants " + want[i] + (whole ? "" : ", damaged"));
                }
                if (whole) last = Math.Max(last, n);
            }
        }
        if (wanted == 0) said.Add("FAIL " + t.Name + " has no safe part to check");
        else if (bad == 0) said.Add("PASS " + t.Name + ": all " + wanted + " safe parts are there");
        return last;
    }

    static void Write(Target t, long n, CountdownEvent ready) {
        try {
            // Unbuffered writes need an aligned buffer, which FileStream takes from us as it is.
            using (var f = new FileStream(t.Path, FileMode.Open, FileAccess.Write, FileShare.ReadWrite, t.Flush ? 4096 : 1, t.Options)) {
                Say(Before + "START " + t.Name + " " + n);
                bool first = true;
                var time = System.Diagnostics.Stopwatch.StartNew();
                while (true) {
                    f.Position = (long)t.Place(n) * t.Size;
                    f.Write(Part(t.Size, n), 0, t.Size);
                    if (t.Flush) f.Flush(true);
                    if (time.ElapsedMilliseconds > 20) {
                        Say(Before + "ACK " + t.Name + " " + n);
                        time.Restart();
                        if (first) ready.Signal();
                        first = false;
                    }
                    n++;
                }
            }
        } catch (Exception e) { Say("FAIL " + t.Name + " " + e.Message); }
    }

    /// Goes on until the power goes.
    public static void Write() {
        var ready = new CountdownEvent(targets.Length);
        foreach (var each in targets) {
            var t = each;
            long next = Check(t, new string[0], new List<string>()) + 1000;
            new Thread(() => Write(t, next, ready)).Start();
        }
        ready.Wait();
        Say("READY");
        Thread.Sleep(Timeout.Infinite);
    }
}
