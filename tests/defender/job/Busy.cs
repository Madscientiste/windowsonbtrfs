using System; using System.ComponentModel; using System.IO; using System.Runtime.InteropServices; using System.Threading;
using Microsoft.Win32.SafeHandles;

// One thread opens a large file again and again, so Defender scans it. Another changes the file through a handle that it
// opened before.
public static class Busy {
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sa, uint how, uint flags, IntPtr t);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, IntPtr data, int length, out int done, IntPtr o);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFilePointerEx(SafeFileHandle h, long to, IntPtr now, uint from);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetEndOfFile(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle h, uint code, long[] input, int length, IntPtr o, int m, out int done, IntPtr ov);
    [DllImport("ktmw32", SetLastError = true)]
    static extern IntPtr CreateTransaction(IntPtr sa, IntPtr id, uint options, uint isolation, uint flags, uint timeout, string text);
    [DllImport("ktmw32", SetLastError = true)]
    static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32")]
    static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileTransacted(string name, uint access, uint share, IntPtr sa, uint how, uint flags, IntPtr t,
        IntPtr transaction, IntPtr version, IntPtr extended);
    [DllImport("kernel32")]
    static extern IntPtr VirtualAlloc(IntPtr a, IntPtr n, uint type, uint protect);

    const int Size = 48 << 20, Page = 4096;
    public static int Opens, Changes;
    static volatile bool stop;

    static void Need(bool ok, string what) {
        if (!ok) throw new Exception(what + ": " + new Win32Exception().Message);
        Changes++;
    }

    // Returns the first error, or nothing.
    public static string Run(string dir, int rounds) {
        string path = Path.Combine(dir, "busy.exe");
        IntPtr sevens = VirtualAlloc(IntPtr.Zero, (IntPtr)Page, 0x3000, 4);
        for (int k = 0; k < Page; k++) Marshal.WriteByte(sevens, k, 7);
        try { for (int round = 0; round < rounds; round++) Round(path, sevens, round); }
        catch (Exception e) { return e.Message; }
        return null;
    }

    static void Round(string path, IntPtr sevens, int round) {
        var data = new byte[Size];
        new Random(round).NextBytes(data);
        data[0] = (byte)'M'; data[1] = (byte)'Z';
        File.WriteAllBytes(path, data);
        using (var direct = CreateFileW(path, 0xC0000000, 7, IntPtr.Zero, 3, 0x20000000, IntPtr.Zero)) {
            if (direct.IsInvalid) throw new Exception("open: " + new Win32Exception().Message);
            var reader = Scans(path);
            using (var cached = new FileStream(path, FileMode.Open, FileAccess.Read, (FileShare)7, 1))
            try {
                int n;
                for (int i = 0; i < 20; i++) {
                    long at = (1 + 3 * i) * Page; // near the start, which every scan reads
                    Need(SetFilePointerEx(direct, at, IntPtr.Zero, 0) && WriteFile(direct, sevens, Page, out n, IntPtr.Zero), "write without the cache");
                    Fill(data, at, 7);
                    Same(cached, data, at);
                    Thread.Sleep(round % 5);
                    at += 2 * Page;
                    // FSCTL_SET_ZERO_DATA
                    Need(DeviceIoControl(direct, 0x980C8, new[] { at, at + Page }, 16, IntPtr.Zero, 0, out n, IntPtr.Zero), "zero a part");
                    Fill(data, at, 0);
                    Same(cached, data, at);
                    Thread.Sleep(round % 5);
                }
                Need(SetFilePointerEx(direct, Size / 2, IntPtr.Zero, 0) && SetEndOfFile(direct), "shorten");
            } finally { stop = true; reader.Join(); }
        }
        var now = File.ReadAllBytes(path);
        if (now.Length != Size / 2) throw new Exception("the file has " + now.Length + " bytes");
        for (int k = 0; k < now.Length; k++) if (now[k] != data[k]) throw new Exception("wrong content at " + k + " in round " + round);
    }

    static Thread Scans(string path) {
        var reader = new Thread(() => {
            while (!stop) {
                try { using (new FileStream(path, FileMode.Open, FileAccess.Read, (FileShare)7)) Interlocked.Increment(ref Opens); }
                catch (IOException) { }
            }
        });
        stop = false;
        reader.Start();
        return reader;
    }

    // Changes the start of a file and makes it longer in a transaction, and cancels that while Defender scans the file.
    // `late` looks once the scans have ended. Returns the first error, or nothing.
    public static string Cancel(string dir, int rounds, bool late) {
        string path = Path.Combine(dir, "cancel.exe");
        var data = new byte[Size];
        new Random(1).NextBytes(data);
        data[0] = (byte)'M'; data[1] = (byte)'Z';
        File.WriteAllBytes(path, data);
        var sevens = new byte[60 * Page];
        for (int k = 0; k < sevens.Length; k++) sevens[k] = 7;
        Opens = 0;
        var reader = Scans(path);
        try {
            using (var cached = new FileStream(path, FileMode.Open, FileAccess.Read, (FileShare)7, 1))
                for (int round = 0; round < rounds; round++) {
                    IntPtr transaction = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, null);
                    Need(transaction != (IntPtr)(-1), "start a transaction");
                    using (var h = CreateFileTransacted(path, 0xC0000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero, transaction, IntPtr.Zero, IntPtr.Zero)) {
                        Need(!h.IsInvalid, "open in a transaction");
                        using (var file = new FileStream(h, FileAccess.ReadWrite, 1)) {
                            file.Position = Page; file.Write(sevens, 0, sevens.Length);
                            file.Position = Size; file.Write(sevens, 0, sevens.Length);
                        }
                    }
                    Thread.Sleep(round % 20);
                    Need(RollbackTransaction(transaction), "cancel");
                    CloseHandle(transaction);
                    if (late) { stop = true; reader.Join(); Thread.Sleep(2000); }
                    for (int i = 1; i <= 60; i++) Same(cached, data, i * Page);
                    using (var file = new FileStream(path, FileMode.Open, FileAccess.ReadWrite, (FileShare)7, 1)) {
                        if (file.Length != Size) throw new Exception("the file has " + file.Length + " bytes");
                        Resize(file, Size + sevens.Length);
                        file.Position = Size;
                        var end = new byte[sevens.Length];
                        file.Read(end, 0, end.Length);
                        foreach (byte b in end) if (b != 0) throw new Exception("the cancelled end of the file is back");
                        Resize(file, Size);
                    }
                    if (late) reader = Scans(path);
                }
        } catch (Exception e) { return e.Message; }
        finally { stop = true; reader.Join(); }
        return Opens < rounds ? "only " + Opens + " scans were asked for" : null;
    }

    // NTFS refuses a new size while a scan has the file mapped (error 1224).
    static void Resize(FileStream file, long size) {
        for (int tries = 0; ; tries++) {
            try { file.SetLength(size); return; }
            catch (IOException e) { if ((e.HResult & 0xffff) != 1224 || tries == 500) throw; }
            Thread.Sleep(10);
        }
    }

    // At once: later, Windows may have dropped an old page by itself.
    static void Same(FileStream file, byte[] data, long at) {
        var now = new byte[Page];
        file.Position = at;
        file.Read(now, 0, Page);
        for (int k = 0; k < Page; k++) if (now[k] != data[at + k]) throw new Exception("a program reads other content at " + (at + k));
    }

    static void Fill(byte[] data, long at, byte value) { for (int k = 0; k < Page; k++) data[at + k] = value; }
}
