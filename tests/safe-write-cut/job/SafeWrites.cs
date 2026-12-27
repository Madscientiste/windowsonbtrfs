using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Ports;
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
        public string Path { get { return @"C:\lab\safe\" + Name + ".bin"; } }
        public int Place(long n) { return (int)((ulong)(n * 2654435761L % 4294967291L) % (ulong)Count); }
    }

    static readonly Target[] targets = {
        new Target { Name = "direct", Size = 4096, Count = 16384, Options = FileOptions.WriteThrough | (FileOptions)0x20000000, Flush = false },
        new Target { Name = "flushed", Size = 1000, Count = 20000, Options = FileOptions.None, Flush = true },
        new Target { Name = "small", Size = 1500, Count = 1, Options = FileOptions.None, Flush = true },
    };

    static SerialPort port;
    static Exception error;

    static void Say(string s) { lock (port) port.Write("\n" + s + "\n"); }

    static byte[] Part(int size, long n) {
        byte[] b = new byte[size];
        new Random((int)n).NextBytes(b);
        BitConverter.GetBytes(n).CopyTo(b, 0);
        using (var md5 = MD5.Create()) md5.ComputeHash(b, 24, size - 24).CopyTo(b, 8);
        return b;
    }

    public static void Make() {
        Directory.CreateDirectory(@"C:\lab\safe");
        foreach (var t in targets)
            using (var f = new FileStream(t.Path, FileMode.Create)) {
                for (int i = 0; i < t.Count; i++) f.Write(Part(t.Size, 0), 0, t.Size);
                f.Flush(true);
            }
    }

    // Each line of safe.txt says: file, first number, last number that was safe.
    static long Check(Target t, string[] safe) {
        long[] want = new long[t.Count];
        long last = 0;
        int bad = 0;
        foreach (string line in safe) {
            string[] w = line.Split(' ');
            if (w[0] != t.Name) continue;
            for (long n = long.Parse(w[1]); n <= long.Parse(w[2]); n++) want[t.Place(n)] = n;
        }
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
                    if (bad++ < 5) Say("BAD " + t.Name + " part " + i + ": has " + n + ", wants " + want[i] + (whole ? "" : ", damaged"));
                }
                if (whole) last = Math.Max(last, n);
            }
        }
        Say("CHECK " + t.Name + " " + bad);
        return last;
    }

    static void Write(Target t, long n) {
        try {
            // Unbuffered writes need an aligned buffer, which FileStream takes from us as it is.
            using (var f = new FileStream(t.Path, FileMode.Open, FileAccess.Write, FileShare.ReadWrite, t.Flush ? 4096 : 1, t.Options)) {
                Say("START " + t.Name + " " + n);
                var time = System.Diagnostics.Stopwatch.StartNew();
                while (true) {
                    f.Position = (long)t.Place(n) * t.Size;
                    f.Write(Part(t.Size, n), 0, t.Size);
                    if (t.Flush) f.Flush(true);
                    if (time.ElapsedMilliseconds > 20) { Say("ACK " + t.Name + " " + n); time.Restart(); }
                    n++;
                }
            }
        } catch (Exception e) { error = e; Say("ERROR " + t.Name + " " + e.Message); }
    }

    public static void Run(string[] safe, bool last) {
        port = new SerialPort("COM1", 115200);
        port.Open();
        long[] next = new long[targets.Length];
        for (int i = 0; i < targets.Length; i++) next[i] = Check(targets[i], safe) + 1000;
        Say("CHECK-DONE");
        if (last) { Thread.Sleep(1000); return; }
        for (int i = 0; i < targets.Length; i++) { int k = i; new Thread(() => Write(targets[k], next[k])).Start(); }
        Thread.Sleep(300000);
    }
}
