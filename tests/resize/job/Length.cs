using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

// The length that the volume itself gives programs, as IOCTL_DISK_GET_LENGTH_INFO.
public static class Length {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint creation, uint flags, IntPtr template);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle handle, uint code, IntPtr input, uint inputSize, out long output, uint outputSize, out uint returned, IntPtr overlapped);

    public static long Of(string volume) {
        using (var handle = CreateFile(@"\\.\" + volume, 0x80000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
            if (handle.IsInvalid) throw new Win32Exception();
            long length;
            uint returned;
            if (!DeviceIoControl(handle, 0x7405c, IntPtr.Zero, 0, out length, 8, out returned, IntPtr.Zero)) throw new Win32Exception();
            return length;
        }
    }
}
