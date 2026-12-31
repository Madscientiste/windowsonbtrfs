// The choice that "wob-snapshot start" leaves for the boot loader, so that a test can leave a wrong one.
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class Firmware
{
    const string Ours = "{6d0a7f15-2b43-4c9e-8f61-0e57b294d83c}", Choice = "WindowsOnBtrfsStartOnce";

    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    struct Privilege { public int Count; public long Id; public int On; }

    [DllImport("advapi32")]
    static extern bool OpenProcessToken(IntPtr process, int access, out IntPtr token);

    [DllImport("advapi32", CharSet = CharSet.Unicode)]
    static extern bool LookupPrivilegeValueW(string system, string name, out long id);

    [DllImport("advapi32")]
    static extern bool AdjustTokenPrivileges(IntPtr token, bool none, ref Privilege wanted, int size, IntPtr before, IntPtr beforeSize);

    [DllImport("kernel32")]
    static extern IntPtr GetCurrentProcess();

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern int GetFirmwareEnvironmentVariableW(string name, string owner, byte[] data, int size);

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetFirmwareEnvironmentVariableExW(string name, string owner, byte[] data, int size, int attributes);

    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileExW(string from, string to, int flags);

    [DllImport("kernel32")]
    static extern bool SetProcessShutdownParameters(int level, int flags);

    static Firmware()
    {
        var wanted = new Privilege { Count = 1, On = 2 };
        IntPtr token;
        OpenProcessToken(GetCurrentProcess(), 0x28, out token);
        LookupPrivilegeValueW(null, "SeSystemEnvironmentPrivilege", out wanted.Id);
        AdjustTokenPrivileges(token, false, ref wanted, 0, IntPtr.Zero, IntPtr.Zero);
    }

    static byte[] Read(string name)
    {
        var data = new byte[256];
        var size = GetFirmwareEnvironmentVariableW(name, Ours, data, data.Length);
        // 203: there is none
        if (size == 0 && Marshal.GetLastWin32Error() != 203) throw new Win32Exception();
        Array.Resize(ref data, size);
        return data;
    }

    public static bool Waits() { return Read(Choice).Length > 0; }

    public static bool Write(int version, long snapshot)
    {
        var data = new byte[32];
        data[0] = (byte)version;
        Array.Copy(Read("WindowsOnBtrfsVolume"), 0, data, 8, 16);
        BitConverter.GetBytes(snapshot).CopyTo(data, 24);
        return SetFirmwareEnvironmentVariableExW(Choice, Ours, data, data.Length, 7);
    }

    // A normal user can't even read the disk's ID there. Gives back Windows' error.
    public static int WriteAsUser()
    {
        return SetFirmwareEnvironmentVariableExW(Choice, Ours, new byte[32], 32, 7) ? 0 : Marshal.GetLastWin32Error();
    }

    // Windows does this at its next start, as an update would.
    public static void MoveLater(string from, string to)
    {
        if (!MoveFileExW(from, to, 4)) throw new Win32Exception();
    }

    // At a restart, Windows ends the programs with a high number first.
    public static void EndAt(int level) { SetProcessShutdownParameters(level, 0); }
}
