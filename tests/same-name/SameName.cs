using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

/// Programs use "create it only if it is new" as a lock, so exactly one of them may succeed.
public static class SameName
{
    const int Programs = 4;

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);

    public static string Run(string folder, int seconds)
    {
        var end = DateTime.UtcNow.AddSeconds(seconds);
        int round = 0;
        for (; DateTime.UtcNow < end; round++)
        {
            string file = Path.Combine(folder, "Name" + round);
            Once(p => p % 2 == 0 ? file : file.ToLowerInvariant());
            if (Directory.GetFiles(folder).Length != 1) throw new Exception(file + " is there more than once");
            // The same for a named stream of a file that exists.
            Once(p => file + ":" + (p % 2 == 0 ? "Stream" : "stream"));
            File.Delete(file);
            if (Directory.GetFiles(folder).Length != 0) throw new Exception(file + " is still there");
        }
        return round + " names";
    }

    static void Once(Func<int, string> name)
    {
        int made = 0, other = 0;
        using (var go = new Barrier(Programs))
        {
            var threads = new Thread[Programs];
            for (int i = 0; i < Programs; i++)
            {
                int n = i;
                threads[n] = new Thread(() =>
                {
                    go.SignalAndWait();
                    // Half of them close it at once, so the name can exist while nobody has it open.
                    using (var h = CreateFile(name(n), 0xC0000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero))
                    {
                        int error = Marshal.GetLastWin32Error();
                        if (!h.IsInvalid) Interlocked.Increment(ref made);
                        else if (error != 80) Interlocked.Exchange(ref other, error);
                        if (n % 2 == 0) Thread.Sleep(1);
                    }
                });
                threads[n].IsBackground = true;
                threads[n].Start();
            }
            foreach (var t in threads) if (!t.Join(30000)) throw new Exception(name(0) + ": a program is stuck");
        }
        if (made != 1 || other != 0) throw new Exception(string.Format("{0}: {1} programs created it, error {2}", name(0), made, other));
    }
}
