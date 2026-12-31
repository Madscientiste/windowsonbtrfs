using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

/// Moves that never copy. The answer is the error of Windows, or 0.
public static class Mover
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct FileOperation
    {
        public IntPtr window;
        public uint what;
        public string from, to;
        public ushort flags;
        public int stopped;
        public IntPtr names;
        public string title;
    }

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileExW(string from, string to, int flags);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileTransactedW(string from, string to, IntPtr progress, IntPtr data, int flags, SafeFileHandle transaction);
    [DllImport("ktmw32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateTransaction(IntPtr rights, IntPtr id, int options, int level, int flags, int timeout, string text);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string path, uint access, int share, IntPtr rights, int how, int flags, IntPtr template);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file, int kind, byte[] info, int size);
    [DllImport("shell32", CharSet = CharSet.Unicode)]
    static extern int SHFileOperationW(ref FileOperation operation);

    const int Replace = 1;

    static int Error(bool done) { return done ? 0 : Marshal.GetLastWin32Error(); }

    public static int Move(string from, string to) { return Error(MoveFileExW(from, to, Replace)); }

    public static int MoveInTransaction(string from, string to)
    {
        // Closing it takes everything back.
        using (var transaction = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, null))
        {
            if (transaction.IsInvalid) throw new Win32Exception();
            return Error(MoveFileTransactedW(from, to, IntPtr.Zero, IntPtr.Zero, Replace, transaction));
        }
    }

    public static int MoveByHandle(string from, string to)
    {
        const uint Delete = 0x10000;
        const int ShareAll = 7, OpenExisting = 3, FileRenameInfo = 3;
        var info = new byte[20 + to.Length * 2 + 2];
        info[0] = Replace;
        BitConverter.GetBytes(to.Length * 2).CopyTo(info, 16);
        Encoding.Unicode.GetBytes(to).CopyTo(info, 20);
        using (var file = CreateFileW(from, Delete, ShareAll, IntPtr.Zero, OpenExisting, 0, IntPtr.Zero))
        {
            if (file.IsInvalid) throw new Win32Exception();
            return Error(SetFileInformationByHandle(file, FileRenameInfo, info, info.Length));
        }
    }

    /// Deletes as Explorer does. It asks before it deletes a file that can't go to the Recycle Bin.
    public static int Recycle(string path)
    {
        const int Delete = 3, Silent = 0x4, NoQuestion = 0x10, AllowUndo = 0x40, NoErrors = 0x400, AskBeforeLoss = 0x4000;
        var operation = new FileOperation { what = Delete, from = path + "\0", flags = Silent | NoQuestion | AllowUndo | NoErrors | AskBeforeLoss };
        return SHFileOperationW(ref operation);
    }
}
