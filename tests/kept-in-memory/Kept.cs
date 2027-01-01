using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public static class Kept
{
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, IntPtr buffer, int length, out int written, IntPtr overlapped);
    [DllImport("kernel32")]
    static extern IntPtr VirtualAlloc(IntPtr address, IntPtr size, uint type, uint protect);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle h, uint code, ref Clone clone, int length, IntPtr output, int outputLength, out int got, IntPtr overlapped);

    [StructLayout(LayoutKind.Sequential)]
    struct Clone { public IntPtr File; public long From, To, Length; }

    const int Size = 1 << 20;

    static void Need(bool ok) { if (!ok) throw new Win32Exception(); }

    static SafeFileHandle Open(string path, uint disposition, uint flags = 0)
    {
        var h = CreateFile(path, 0xC0000000, 7, IntPtr.Zero, disposition, flags, IntPtr.Zero);
        Need(!h.IsInvalid);
        return h;
    }

    static void Write(SafeFileHandle h, long at, byte value, int length = 1)
    {
        using (var f = new FileStream(h, FileAccess.ReadWrite, 1))
        {
            var b = new byte[length];
            for (int i = 0; i < length; i++) b[i] = value;
            f.Position = at;
            f.Write(b, 0, length);
        }
    }

    static byte[] Read(string path)
    {
        using (var h = CreateFile(path, 0x80000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero))
        {
            Need(!h.IsInvalid);
            using (var f = new FileStream(h, FileAccess.Read, 1))
            {
                var b = new byte[f.Length];
                for (int n = 0, got; n < b.Length; n += got) if ((got = f.Read(b, n, b.Length - n)) == 0) throw new EndOfStreamException();
                return b;
            }
        }
    }

    // Which bytes of FROM to TO are not VALUE.
    static string Differs(byte[] b, int from, int to, byte value)
    {
        for (int i = from; i < to; i++) if (b[i] != value) return "byte " + i + " is " + b[i] + ", not " + value;
        return null;
    }

    // Each case starts with a closed file full of 7, which Windows has just read. Returns what is wrong, or null.
    public static string Case(string path, string name)
    {
        long end = 0;
        bool stream = name.EndsWith("stream");
        int size = stream ? 8000 : Size;
        if (stream) { File.WriteAllText(path, "x"); path += ":s"; }
        Write(Open(path, 2), 0, 7, size);
        Read(path);
        switch (name)
        {
            case "replaced": case "replaced stream": Write(Open(path, 2), end = size / 2, 1); break;
            case "emptied":
                using (var h = Open(path, 5)) { }
                Write(Open(path, 3), end = size / 2, 1);
                break;
            case "shorter, then longer":
                using (var f = File.Open(path, FileMode.Open)) f.SetLength(10);
                Write(Open(path, 3), end = size / 2, 1);
                return Differs(Read(path), 0, 10, 7) ?? Differs(Read(path), 10, (int)end, 0);
            case "deleted and made again": File.Delete(path); Write(Open(path, 1), end = size / 2, 1); break;
            case "written past the cache":
                var memory = VirtualAlloc(IntPtr.Zero, (IntPtr)4096, 0x3000, 4);
                int done;
                using (var h = Open(path, 3, 0x20000000)) Need(WriteFile(h, memory, 4096, out done, IntPtr.Zero) && done == 4096);
                return Differs(Read(path), 0, 4096, 0) ?? Differs(Read(path), 4096, size, 7);
            case "made of another file's blocks":
                Write(Open(path + ".from", 2), 0, 9, size);
                using (var from = Open(path + ".from", 3))
                using (var to = Open(path, 3))
                {
                    var clone = new Clone { File = from.DangerousGetHandle(), Length = 65536 };
                    Need(DeviceIoControl(to, 0x98344, ref clone, Marshal.SizeOf(typeof(Clone)), IntPtr.Zero, 0, out done, IntPtr.Zero));
                }
                return Differs(Read(path), 0, 65536, 9) ?? Differs(Read(path), 65536, size, 7);
        }
        return Differs(Read(path), 0, (int)end, 0);
    }

    public static void Make(string path, int megabytes) { Write(Open(path, 2), 0, 7, megabytes << 20); }
    public static int Length(string path) { return Read(path).Length; }
}
