using System;
using System.IO;
using System.Threading;

public static class Shrink
{
    // The small one is like the settings file that first froze Windows.
    static readonly int[] Sizes = { 288, 5000, 70000, 600000 };

    /// Returns the number of rounds, or throws when a program is stuck or reads a wrong byte.
    public static long Run(string folder, int programs, int seconds)
    {
        var rounds = new long[programs];
        Exception error = null;
        var end = DateTime.UtcNow.AddSeconds(seconds);
        var threads = new Thread[programs];
        for (int i = 0; i < programs; i++)
        {
            int n = i;
            threads[n] = new Thread(() =>
            {
                try
                {
                    while (DateTime.UtcNow < end && error == null)
                    {
                        if (n % 4 == 0) Round(folder, n, rounds[n]);
                        else Shared(folder, n, rounds[n]);
                        Interlocked.Increment(ref rounds[n]);
                    }
                }
                catch (Exception e) { error = e; }
            });
            threads[n].IsBackground = true;
            threads[n].Start();
        }
        foreach (var t in threads)
            if (!t.Join(end - DateTime.UtcNow + TimeSpan.FromSeconds(30)))
                throw new Exception("a program is stuck");
        if (error != null) throw error;
        long all = 0;
        foreach (var r in rounds) all += r;
        return all;
    }

    static void Round(string folder, int n, long round)
    {
        string path = Path.Combine(folder, "file" + n);
        int size = Sizes[(n + round) % Sizes.Length];
        byte fill = (byte)(1 + round % 255);
        var data = new byte[size];
        for (int i = 0; i < size; i++) data[i] = fill;
        // Closing it drops it from the cache, so the next read has to fetch it again.
        File.WriteAllBytes(path, data);

        // Half of the rounds keep a few bytes, so the last page stays in use.
        int keep = round % 2 == 0 ? 0 : size / 3;
        using (var f = new FileStream(path, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite, 1, FileOptions.SequentialScan))
        {
            var part = new byte[100];
            for (int i = 0; i < 1 + round % 3; i++) Check(f, part, fill, part.Length);
            f.SetLength(keep);
            // What was cut off must come back as zeroes.
            f.SetLength(size);
            f.Position = 0;
            var all = new byte[size];
            Check(f, all, fill, keep);
        }
    }

    /// One program shortens a file and fills it again while two others open, read and close it.
    /// Closing it for the last time drops its cache, and that must not disturb who opens it next.
    static void Shared(string folder, int n, long round)
    {
        string path = Path.Combine(folder, "shared" + n / 4);
        int size = Sizes[n / 4 % Sizes.Length];
        var data = new byte[size];
        using (var f = new FileStream(path, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.ReadWrite, 1, round % 2 == 0 ? FileOptions.SequentialScan : FileOptions.None))
        {
            f.Read(data, 0, size);
            if (n % 4 != 1) return;
            f.SetLength(0);
            f.Position = 0;
            f.Write(data, 0, size);
        }
    }

    static void Check(FileStream f, byte[] into, byte fill, int kept)
    {
        long start = f.Position;
        int n = 0, got;
        while (n < into.Length && (got = f.Read(into, n, into.Length - n)) > 0) n += got;
        for (int i = 0; i < n; i++)
            if (into[i] != (i < kept ? fill : 0))
                throw new Exception(string.Format("{0}: byte {1} is {2}", f.Name, start + i, into[i]));
    }
}
