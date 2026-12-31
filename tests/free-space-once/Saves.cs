using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public static class Saves
{
    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle h, IntPtr e, IntPtr apc, IntPtr context, long[] status, uint code, IntPtr input, int inputLength, int[] output, int outputLength);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool FlushFileBuffers(SafeFileHandle h);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);

    // How often the lists of data chunks were saved, and how often for nothing. Null when the driver doesn't count.
    public static int[] Count(string file)
    {
        var answer = new int[2];
        using (var f = File.OpenRead(file))
            return NtFsControlFile(f.SafeFileHandle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new long[2], 0x2223C0, IntPtr.Zero, 0, answer, 8) == 0 ? answer : null;
    }

    static void SaveAll()
    {
        using (var h = CreateFile(@"\\.\C:", 0xC0000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero))
            if (h.IsInvalid || !FlushFileBuffers(h)) throw new Win32Exception();
    }

    static byte[] Content(int round, int i)
    {
        var b = new byte[4096 * (1 + i % 5)];
        new Random(round * 10000 + i).NextBytes(b);
        return b;
    }

    // Leaves many small holes in the free space, and saves the whole volume after each round.
    public static void Churn(string dir, int rounds)
    {
        for (int round = 0; round < rounds; round++)
        {
            for (int i = 0; i < 2000; i++) File.WriteAllBytes(Path.Combine(dir, round + "-" + i), Content(round, i));
            SaveAll();
            for (int i = 0; i < 2000; i += 2) File.Delete(Path.Combine(dir, round + "-" + i));
            SaveAll();
        }
    }

    public static int Wrong(string dir, int rounds)
    {
        int wrong = 0;
        for (int round = 0; round < rounds; round++)
            for (int i = 1; i < 2000; i += 2)
            {
                var want = Content(round, i);
                var got = File.ReadAllBytes(Path.Combine(dir, round + "-" + i));
                if (Convert.ToBase64String(got) != Convert.ToBase64String(want)) wrong++;
            }
        return wrong;
    }
}
