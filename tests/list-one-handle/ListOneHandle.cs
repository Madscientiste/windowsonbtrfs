using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class ListOneHandle {
    const int Threads = 4, Files = 500, FileNames = 12;
    const uint NoMoreFiles = 0x80000006, Pending = 0x103;

    [StructLayout(LayoutKind.Sequential)]
    struct UnicodeString { public ushort Length, MaximumLength; public IntPtr Buffer; }

    [DllImport("ntdll")]
    static extern uint NtQueryDirectoryFile(SafeFileHandle dir, SafeWaitHandle done, IntPtr apc, IntPtr context, IntPtr io, IntPtr buffer,
        int length, int what, bool single, ref UnicodeString pattern, bool restart);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string path, uint access, int share, IntPtr security, int how, uint flags, IntPtr template);

    static string error;

    // Memory for the requests of one thread, which Windows may still write to after the call.
    class Asker {
        readonly IntPtr buffer = Marshal.AllocHGlobal(4096), io = Marshal.AllocHGlobal(16);
        readonly ManualResetEvent done = new ManualResetEvent(false);
        UnicodeString pattern;

        public Asker(string text) {
            pattern.Buffer = Marshal.StringToHGlobalUni(text);
            pattern.Length = pattern.MaximumLength = (ushort)(text.Length * 2);
        }

        // The next names of the listing, or null at its end.
        public List<string> Next(SafeFileHandle dir, int length, bool restart) {
            var none = new UnicodeString();
            uint status = restart
                ? NtQueryDirectoryFile(dir, done.SafeWaitHandle, IntPtr.Zero, IntPtr.Zero, io, buffer, length, FileNames, false, ref pattern, true)
                : NtQueryDirectoryFile(dir, done.SafeWaitHandle, IntPtr.Zero, IntPtr.Zero, io, buffer, length, FileNames, false, ref none, false);
            if (status == Pending) {
                done.WaitOne();
                status = (uint)Marshal.ReadInt32(io);
            }
            if (status == NoMoreFiles) return null;
            if (status != 0) throw new IOException("a list ended with 0x" + status.ToString("X8"));

            var names = new List<string>();
            for (int at = 0, step = 1; step != 0; at += step) {
                step = Marshal.ReadInt32(buffer, at);
                names.Add(Marshal.PtrToStringUni(buffer + at + 12, Marshal.ReadInt32(buffer, at + 8) / 2));
            }
            return names;
        }
    }

    static void InThreads(Action<int> work) {
        var threads = Enumerable.Range(0, Threads).Select(n => new Thread(() => {
            try { work(n); } catch (Exception e) { error = e.Message; }
        }) { IsBackground = true }).ToList();
        threads.ForEach(t => t.Start());
        foreach (var thread in threads)
            if (!thread.Join(60000)) error = "Windows froze a thread";
        if (error != null) throw new Exception(error);
    }

    static SafeFileHandle Open(string folder) {
        for (int i = 0; i < Files; i++) File.WriteAllText(folder + @"\file-" + i.ToString("000") + ".txt", "");
        var dir = CreateFileW(folder, 0x100001, 7, IntPtr.Zero, 3, 0x42000000, IntPtr.Zero);
        if (dir.IsInvalid) throw new IOException("the folder does not open: " + Marshal.GetLastWin32Error());
        return dir;
    }

    public static long OwnPatterns(string folder, int seconds) {
        var end = DateTime.Now.AddSeconds(seconds);
        long lists = 0;
        using (var dir = Open(folder)) InThreads(n => {
            string last = n + ".txt";
            var asker = new Asker("file-" + new string('*', 1 + n * 40) + last);
            while (DateTime.Now < end && error == null) {
                foreach (string name in asker.Next(dir, 4096, true))
                    if (!name.EndsWith(last)) throw new Exception("a list for *" + last + " had " + name);
                Interlocked.Increment(ref lists);
            }
        });
        return lists;
    }

    public static int SharedLists(string folder, int seconds) {
        var end = DateTime.Now.AddSeconds(seconds);
        int lists = 0;
        using (var dir = Open(folder)) for (; DateTime.Now < end; lists++) {
            var all = new Asker("*").Next(dir, 512, true);
            InThreads(n => {
                var asker = new Asker("*");
                for (var names = asker.Next(dir, 512, false); names != null; names = asker.Next(dir, 512, false))
                    lock (all) all.AddRange(names);
            });
            // The folder and the one above it are in the list too.
            int different = all.Distinct().Count();
            if (all.Count != Files + 2 || different != Files + 2)
                throw new Exception("a list had " + all.Count + " names, " + different + " of them different");
        }
        return lists;
    }
}
