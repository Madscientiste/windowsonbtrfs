using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

// Reserves space for a file, so the driver gives it new chunks at once.
public static class Fill {
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref long size, int length);

    public static void Reserve(FileStream file, long size) {
        // 5 is FileAllocationInfo.
        if (!SetFileInformationByHandle(file.SafeFileHandle, 5, ref size, 8)) throw new Win32Exception();
    }
}
