using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class GrowingFile
{
    const int Writers = 2, Block = 64, Room = 64 << 20;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle h, int type, ref long size, int length);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool GetFileSizeEx(SafeFileHandle h, out long size);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle h, byte[] buffer, int length, out int written, IntPtr overlapped);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFilePointerEx(SafeFileHandle h, long distance, IntPtr position, uint method);

    static void Need(bool ok, string what) { if (!ok) throw new Exception(what + ": " + new Win32Exception().Message); }

    static SafeFileHandle Open(string path)
    {
        var h = CreateFile(path, 0xC0000000, 7, IntPtr.Zero, 4, 0, IntPtr.Zero);
        Need(!h.IsInvalid, "open");
        return h;
    }

    public static string Run(string path, int seconds)
    {
        long step = -1, tries = 0, wrong = 0;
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
        foreach (var t in threads) t.Join();
        foreach (var f in files) f.Dispose();
        if (broken != null) return "FAIL " + broken;
        return (wrong == 0 ? "PASS" : "FAIL") + " " + wrong + " wrong sizes in " + tries + " tries" + (wrong == 0 ? "" : ", the first: " + first);
    }
}
