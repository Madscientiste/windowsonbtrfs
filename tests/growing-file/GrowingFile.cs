using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class GrowingFile
{
    const int Writers = 2, Block = 4096, Room = 4 << 20;
    const uint NoBuffering = 0x20000000;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle h, int type, ref long size, int length);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool GetFileSizeEx(SafeFileHandle h, out long size);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, byte[] buffer, int length, out int written, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool ReadFile(SafeFileHandle h, IntPtr buffer, int length, out int read, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern IntPtr VirtualAlloc(IntPtr address, IntPtr size, uint type, uint protect);
    [DllImport("kernel32")]
    static extern bool VirtualFree(IntPtr address, IntPtr size, uint type);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFilePointerEx(SafeFileHandle h, long distance, IntPtr position, uint method);

    static void Need(bool ok, string what) { if (!ok) throw new Exception(what + ": " + new Win32Exception().Message); }

    static SafeFileHandle Open(string path, uint flags = 0)
    {
        var h = CreateFile(path, 0xC0000000, 7, IntPtr.Zero, 4, flags, IntPtr.Zero);
        Need(!h.IsInvalid, "open");
        return h;
    }

    // Reads what the disk has, past the cache. A block that was dropped comes back as zeros, or not at all.
    static int Lost(string path, long size)
    {
        int lost = 0, got;
        var memory = VirtualAlloc(IntPtr.Zero, (IntPtr)Room, 0x3000, 4);
        Need(memory != IntPtr.Zero, "memory");
        try
        {
            using (var h = Open(path, NoBuffering)) Need(ReadFile(h, memory, (int)size, out got, IntPtr.Zero), "read");
            for (int at = 0; at < size; at += Block) if (at >= got || Marshal.ReadByte(memory, at) != 1) lost++;
        }
        finally { VirtualFree(memory, IntPtr.Zero, 0x8000); }
        return lost;
    }

    public static string Run(string path, int seconds)
    {
        long step = -1, tries = 0, wrong = 0, lost = 0, blocks = 0;
        string first = "", broken = null;
        int arrived = 0;
        bool stop = false;
        var clock = Stopwatch.StartNew();
        var threads = new Thread[Writers];
        var files = new SafeFileHandle[Writers];
        for (int i = 0; i < Writers; i++) files[i] = Open(path);
        // Only a write inside the space that a file already has takes the fast way.
        long room = Room;
        Need(SetFileInformationByHandle(files[0], 5, ref room, 8), "make room");

        // The last writer to arrive checks the size, and lets both go on at the same moment.
        Action check = () =>
        {
            long size, want = ++step * Writers * Block;
            Need(GetFileSizeEx(files[0], out size), "size");
            if (step > 0) tries++;
            if (size != want && wrong++ == 0) first = "the size is " + size + ", not " + want;
            if (want + Writers * Block > Room)
            {
                lost += Lost(path, want);
                blocks += want / Block;
                long none = 0;
                Need(SetFileInformationByHandle(files[0], 6, ref none, 8), "empty the file");
                Need(SetFileInformationByHandle(files[0], 5, ref room, 8), "make room");
                step = 0;
            }
            if (clock.Elapsed.TotalSeconds > seconds) stop = true;
        };
        long round = 0;
        ParameterizedThreadStart work = o =>
        {
            int me = (int)o, done;
            var data = new byte[Block];
            data[0] = 1;
            try
            {
                for (long mine = 0; ; mine++)
                {
                    if (Interlocked.Increment(ref arrived) == Writers)
                    {
                        check();
                        arrived = 0;
                        Volatile.Write(ref round, mine + 1);
                    }
                    else while (Volatile.Read(ref round) <= mine) if (Volatile.Read(ref broken) != null) return;
                    if (stop) return;
                    long at = (step * Writers + me) * Block;
                    Need(SetFilePointerEx(files[me], at, IntPtr.Zero, 0), "seek");
                    Need(WriteFile(files[me], data, Block, out done, IntPtr.Zero) && done == Block, "write");
                }
            }
            catch (Exception e) { Volatile.Write(ref broken, e.Message); }
        };
        for (int i = 0; i < Writers; i++) (threads[i] = new Thread(work)).Start(i);
        // Saves the file all the time, so that some pages go to the disk between a write and its new size.
        var saver = new Thread(() =>
        {
            using (var h = Open(path)) while (!Volatile.Read(ref stop) && Volatile.Read(ref broken) == null) FlushFileBuffers(h);
        });
        saver.Start();
        foreach (var t in threads) t.Join();
        saver.Join();
        foreach (var f in files) f.Dispose();
        if (broken != null) return "FAIL " + broken;
        if (blocks == 0) return "FAIL the file never became full, so its content was not checked";
        return (wrong + lost == 0 ? "PASS " : "FAIL ") + wrong + " wrong sizes in " + tries + " tries" + (wrong == 0 ? "" : " (" + first + ")")
            + ", " + lost + " of " + blocks + " blocks lost";
    }
}
