using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class NewNodes
{
    const uint CreateSubvol = 0x2220A9, CreateSnapshot = 0x2220AD, Mknod = 0x222101;

    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("ntdll")]
    static extern int NtFsControlFile(SafeFileHandle h, IntPtr e, IntPtr apc, IntPtr context, IntPtr[] io, uint code, byte[] input, int inputSize, IntPtr output, int outputSize);

    static SafeFileHandle Folder(string path)
    {
        var h = CreateFile(path, 0x1201BF, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero);
        if (h.IsInvalid) throw new Exception(path + ": " + new Win32Exception().Message);
        return h;
    }

    static void Ask(SafeFileHandle h, uint code, byte[] input, string what)
    {
        int status = NtFsControlFile(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, new IntPtr[2], code, input, input.Length, IntPtr.Zero, 0);
        if (status != 0) throw new Exception(what + ": 0x" + status.ToString("X8"));
    }

    // The request's fixed part, with the length of the name in its last two bytes. The name follows.
    static byte[] Named(byte[] head, string name)
    {
        var text = Encoding.Unicode.GetBytes(name);
        var all = new byte[head.Length + text.Length];
        head.CopyTo(all, 0);
        BitConverter.GetBytes((ushort)text.Length).CopyTo(all, head.Length - 2);
        text.CopyTo(all, head.Length);
        return all;
    }

    public static string Run(string root, int seconds)
    {
        Directory.CreateDirectory(root);
        string broken = null;
        int made = 0, snapshots = 0;
        bool stop = false;
        using (var top = Folder(root))
        {
            Ask(top, CreateSubvol, Named(new byte[10], "sub"), "subvolume");
            using (var sub = Folder(root + @"\sub"))
            {
                var threads = new Thread[3];
                for (int i = 0; i < threads.Length; i++)
                {
                    int me = i;
                    (threads[i] = new Thread(() =>
                    {
                        try
                        {
                            var pipe = new byte[26];
                            pipe[8] = 5;
                            for (int n = 0; !Volatile.Read(ref stop); n++)
                            {
                                Ask(sub, Mknod, Named(pipe, me + "-" + n), "new file");
                                Interlocked.Increment(ref made);
                            }
                        }
                        catch (Exception e) { broken = e.Message; }
                    })).Start();
                }
                var clock = Stopwatch.StartNew();
                try
                {
                    var ask = new byte[18];
                    BitConverter.GetBytes(sub.DangerousGetHandle().ToInt64()).CopyTo(ask, 0);
                    while (clock.Elapsed.TotalSeconds < seconds && broken == null)
                        Ask(top, CreateSnapshot, Named(ask, "snap" + snapshots++), "snapshot");
                }
                catch (Exception e) { broken = e.Message; }
                Volatile.Write(ref stop, true);
                foreach (var t in threads) t.Join();
            }
        }
        return broken != null ? "FAIL " + broken : "PASS " + made + " new files during " + snapshots + " snapshots";
    }
}
