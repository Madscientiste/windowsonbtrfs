using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class RandomWrites
{
    const int Max = 24 << 20, Block = 4096;
    const uint NoBuffering = 0x20000000, WriteThrough = 0x80000000;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle h, uint code, byte[] input, int inputSize, byte[] output, int outputSize, out int returned, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle h, int type, ref long size, int length);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true)]
    static extern IntPtr VirtualAlloc(IntPtr address, IntPtr size, uint type, uint protect);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool ReadFile(SafeFileHandle h, IntPtr buffer, int length, out int read, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, IntPtr buffer, int length, out int written, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFilePointerEx(SafeFileHandle h, long distance, IntPtr position, uint method);

    static void Need(bool ok, string what) { if (!ok) throw new Exception(what + ": " + new Win32Exception().Message); }

    static SafeFileHandle Open(string path, uint flags)
    {
        var h = CreateFile(path, 0xC0000000, 7, IntPtr.Zero, 4, flags, IntPtr.Zero);
        Need(!h.IsInvalid, "open");
        return h;
    }

    static void Transfer(SafeFileHandle h, IntPtr buffer, long at, int length, bool write)
    {
        int done;
        Need(SetFilePointerEx(h, at, IntPtr.Zero, 0), "seek");
        Need(write ? WriteFile(h, buffer, length, out done, IntPtr.Zero) : ReadFile(h, buffer, length, out done, IntPtr.Zero), write ? "write" : "read");
        if (write && done != length) throw new Exception("short write");
    }

    static string Compare(SafeFileHandle h, IntPtr buffer, byte[] model, int size)
    {
        long real = new FileInfo(names[Thread.CurrentThread.ManagedThreadId]).Length;
        if (real != size) return "size is " + real + ", not " + size;
        if (size == 0) return null;
        Transfer(h, buffer, 0, (size + Block - 1) / Block * Block, false);
        var data = new byte[size];
        Marshal.Copy(buffer, data, 0, size);
        for (int i = 0; i < size; i++)
            if (data[i] != model[i]) return "wrong byte at " + i + " of " + size;
        return null;
    }

    static readonly Dictionary<int, string> names = new Dictionary<int, string>();

    static string Work(string path, int seed, int seconds)
    {
        lock (names) names[Thread.CurrentThread.ManagedThreadId] = path;
        var random = new Random(seed);
        var model = new byte[Max];
        int size = 0, none, i = 0;
        var counts = new int[8];
        var buffer = VirtualAlloc(IntPtr.Zero, (IntPtr)Max, 0x3000, 4);
        var end = DateTime.Now.AddSeconds(seconds);
        // The second handle asks for each write to be safe.
        using (var h = Open(path, NoBuffering))
        using (var safe = Open(path, NoBuffering | WriteThrough))
        using (var cached = Open(path, 0))
        {
            Need(DeviceIoControl(h, 0x900C4, null, 0, null, 0, out none, IntPtr.Zero), "set sparse");
            for (; DateTime.Now < end; i++)
            {
                int kind = random.Next(100), at = random.Next(Max / Block) * Block, length = Math.Min(Max - at, (1 + random.Next(random.Next(20) == 0 ? 256 : 4)) * Block);
                string what = "";
                if (kind < 78)
                {
                    var data = new byte[length];
                    random.NextBytes(data);
                    var target = kind < 60 ? h : kind < 66 ? safe : cached;
                    if (target == cached) { at += random.Next(Block); length = Math.Min(length - random.Next(Block - 1), Max - at); }
                    Marshal.Copy(data, 0, buffer, length);
                    Transfer(target, buffer, at, length, true);
                    if (target == cached) Need(FlushFileBuffers(cached), "flush");
                    Buffer.BlockCopy(data, 0, model, at, length);
                    size = Math.Max(size, at + length);
                    what = "write"; counts[0]++;
                }
                else if (kind < 84 && size > 0)
                {
                    int from = Math.Min(at, size), to = Math.Min(from + length, size);
                    var zero = new byte[16];
                    BitConverter.GetBytes((long)from).CopyTo(zero, 0);
                    BitConverter.GetBytes((long)to).CopyTo(zero, 8);
                    Need(DeviceIoControl(h, 0x980C8, zero, 16, null, 0, out none, IntPtr.Zero), "zero");
                    Array.Clear(model, from, to - from);
                    what = "zero"; counts[1]++;
                }
                else if (kind < 86)
                {
                    long wanted = random.Next(4) == 0 ? random.Next(Max) : Math.Min(Max, size + random.Next(1 << 20));
                    Need(SetFileInformationByHandle(h, 6, ref wanted, 8), "set size");
                    if (wanted < size) Array.Clear(model, (int)wanted, size - (int)wanted);
                    size = (int)wanted;
                    what = "size"; counts[2]++;
                }
                else if (kind < 90)
                {
                    long room = Math.Min(Max, (size + random.Next(1 << 20)) / Block * (long)Block + Block);
                    Need(SetFileInformationByHandle(h, 5, ref room, 8), "reserve");
                    what = "reserve"; counts[3]++;
                }
                else if (kind < 94 && size > 2 * length && size > at + length)
                {
                    int to = random.Next((size - length) / Block) * Block;
                    if (Math.Abs(to - at) < length) continue;
                    var copy = new byte[32];
                    BitConverter.GetBytes(h.DangerousGetHandle().ToInt64()).CopyTo(copy, 0);
                    BitConverter.GetBytes((long)at).CopyTo(copy, 8);
                    BitConverter.GetBytes((long)to).CopyTo(copy, 16);
                    BitConverter.GetBytes((long)length).CopyTo(copy, 24);
                    if (!DeviceIoControl(h, 0x98344, copy, 32, null, 0, out none, IntPtr.Zero)) { counts[7]++; continue; } // NTFS has no such copy
                    Buffer.BlockCopy(model, at, model, to, length);
                    what = "share"; counts[4]++;
                }
                else { Need(FlushFileBuffers(h), "flush"); what = "flush"; counts[5]++; }

                if (i % 50 == 0 || random.Next(200) == 0)
                {
                    counts[6]++;
                    var wrong = Compare(h, buffer, model, size);
                    if (wrong != null) return "FAIL " + Path.GetFileName(path) + ": " + wrong + ", after step " + i + " (" + what + " at " + at + ", " + length + ")";
                }
            }
            var last = Compare(h, buffer, model, size);
            if (last != null) return "FAIL " + Path.GetFileName(path) + ": " + last + " at the end";
        }
        return "PASS " + Path.GetFileName(path) + ": " + i + " steps (" + counts[0] + " writes, " + counts[1] + " zeroes, " + counts[2] + " sizes, "
            + counts[3] + " reserves, " + counts[4] + " shares, " + counts[5] + " flushes, " + counts[6] + " comparisons, " + counts[7] + " refused shares)";
    }

    public static string[] Run(string dir, int seed, int seconds)
    {
        var results = new string[4];
        var threads = new Thread[4];
        for (int i = 0; i < 4; i++)
        {
            int n = i;
            threads[n] = new Thread(() =>
            {
                try { results[n] = Work(Path.Combine(dir, n + ".bin"), seed + n, seconds); }
                catch (Exception e) { results[n] = "FAIL " + n + ".bin: " + e.Message; }
            });
            threads[n].Start();
        }
        foreach (var t in threads) t.Join();
        return results;
    }
}
