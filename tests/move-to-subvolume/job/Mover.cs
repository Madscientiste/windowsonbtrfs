using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

public static class Mover {
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileExW(string from, string to, int flags);
    [DllImport("ktmw32", SetLastError = true)]
    static extern IntPtr CreateTransaction(IntPtr security, IntPtr uow, uint options, uint isolation, uint flags, uint timeout, string description);
    [DllImport("ktmw32")]
    static extern bool RollbackTransaction(IntPtr transaction);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetFileAttributesTransactedW(string path, FileAttributes attributes, IntPtr transaction);
    [DllImport("kernel32")]
    static extern bool CloseHandle(IntPtr handle);

    // Replaces a file, and never copies. The answer is the error of Windows, or 0.
    public static int Move(string from, string to) {
        return MoveFileExW(from, to, 1) ? 0 : Marshal.GetLastWin32Error();
    }

    // Moves a folder with 200 files out of `work` and back, while transactions change `work` itself.
    public static string DuringTransactions(string work, string subvolume, int seconds) {
        string here = work + @"\busy", there = subvolume + @"\busy";
        long moves = 0, changes = 0;
        bool stop = false;
        Directory.CreateDirectory(here);
        for (int i = 0; i < 200; i++) File.WriteAllText(here + @"\" + i, "busy");

        var mover = new Thread(() => {
            while (!stop)
                if (Move(here, there) == 0) {
                    moves++;
                    while (!stop && Move(there, here) != 0) Thread.Sleep(1);
                }
        }) { IsBackground = true };
        var changer = new Thread(() => {
            for (int i = 0; !stop; i++) {
                IntPtr t = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "lab");
                if (SetFileAttributesTransactedW(work, i % 2 == 0 ? FileAttributes.Hidden : FileAttributes.Normal, t)) changes++;
                RollbackTransaction(t);
                CloseHandle(t);
            }
        }) { IsBackground = true };
        mover.Start();
        changer.Start();
        Thread.Sleep(seconds * 1000);
        stop = true;
        // A slow disk may need a while for the last move. A frozen one never ends.
        bool ended = mover.Join(60000) && changer.Join(60000);
        return (ended && moves > 0 && changes > 0 ? "PASS" : "FAIL") + " " + moves + " moves during " + changes +
               " transactions" + (ended ? "" : ", and then Windows was frozen");
    }
}
