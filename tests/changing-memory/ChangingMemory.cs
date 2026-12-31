using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class ChangingMemory
{
    const int Files = 40, Size = 1 << 20, Block = 4096;
    const uint NoBuffering = 0x20000000, WriteThrough = 0x80000000;

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint creation, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool WriteFile(SafeFileHandle file, IntPtr data, int length, out int written, ref NativeOverlapped at);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool ReadFile(SafeFileHandle file, IntPtr data, int length, out int read, ref NativeOverlapped at);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle file);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr CreateFileMapping(SafeFileHandle file, IntPtr security, uint protect, int high, int low, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr MapViewOfFile(IntPtr mapping, uint access, int high, int low, IntPtr length);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool FlushViewOfFile(IntPtr view, IntPtr length);
    [DllImport("kernel32.dll")]
    static extern bool UnmapViewOfFile(IntPtr view);
    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr VirtualAlloc(IntPtr at, IntPtr length, uint type, uint protect);

    static volatile bool stop;
    static long changes;

    static void Need(bool ok, string what)
    {
        if (!ok) throw new Exception(what + ": " + new Win32Exception(Marshal.GetLastWin32Error()).Message);
    }

    static void Change(IntPtr memory)
    {
        for (int n = 1; !stop; n++)
        {
            for (int i = 8; i < Size; i += Block) Marshal.WriteInt32(memory, i, n);
            changes++;
        }
    }

    static void Write(string name, uint flags, bool mapped, IntPtr memory)
    {
        using (var file = CreateFile(name, 0xC0000000, 7, IntPtr.Zero, 2, flags, IntPtr.Zero))
        {
            Need(!file.IsInvalid, "create " + name);
            IntPtr mapping = IntPtr.Zero, target = memory;
            if (mapped)
            {
                mapping = CreateFileMapping(file, IntPtr.Zero, 4, 0, Size, null);
                Need(mapping != IntPtr.Zero, "map " + name);
                target = MapViewOfFile(mapping, 2, 0, 0, (IntPtr)Size);
                Need(target != IntPtr.Zero, "view " + name);
            }
            stop = false;
            long before = changes;
            var thread = new Thread(() => Change(target));
            thread.Start();
            while (Interlocked.Read(ref changes) == before) Thread.Sleep(1);
            try
            {
                for (int i = 0; i < 5; i++)
                {
                    int written;
                    var at = new NativeOverlapped();
                    if (mapped) Need(FlushViewOfFile(target, IntPtr.Zero), "flush " + name);
                    else Need(WriteFile(file, memory, Size, out written, ref at) && written == Size, "write " + name);
                }
            }
            finally { stop = true; thread.Join(); }
            if (mapped) { UnmapViewOfFile(target); CloseHandle(mapping); }
            Need(FlushFileBuffers(file), "save " + name);
        }
    }

    static int Unreadable(string name, IntPtr memory)
    {
        int bad = 0;
        using (var file = CreateFile(name, 0x80000000, 7, IntPtr.Zero, 3, NoBuffering, IntPtr.Zero))
        {
            Need(!file.IsInvalid, "open " + name);
            for (int i = 0; i < Size; i += Block)
            {
                int read;
                var at = new NativeOverlapped { OffsetLow = i };
                if (!ReadFile(file, memory, Block, out read, ref at) || read != Block) bad++;
            }
        }
        return bad;
    }

    public static string[] Run(string folder)
    {
        var lines = new List<string>();
        IntPtr memory = VirtualAlloc(IntPtr.Zero, (IntPtr)Size, 0x3000, 4);
        Need(memory != IntPtr.Zero, "get memory");
        foreach (var way in new[] { "direct", "direct and write-through", "mapped" })
        {
            int bad = 0;
            uint flags = way == "mapped" ? 0 : way == "direct" ? NoBuffering : NoBuffering | WriteThrough;
            for (int i = 0; i < Files; i++)
            {
                string name = folder + "\\" + way + i;
                Write(name, flags, way == "mapped", memory);
                bad += Unreadable(name, memory);
            }
            lines.Add(string.Format("{0} {1}: {2} of {3} blocks can't be read", bad == 0 ? "PASS" : "FAIL", way, bad, Files * Size / Block));
        }
        return lines.ToArray();
    }
}
