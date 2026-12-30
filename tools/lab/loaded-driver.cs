// Says which btrfs driver Windows runs. The job runner (answer/lab-runner.ps1) puts the answer in out\driver.txt.
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;

public static class LoadedDriver {
    [DllImport("ntdll.dll")]
    static extern int NtQuerySystemInformation(int kind, byte[] data, int size, out int needed);

    public static string Report() {
        int size;
        NtQuerySystemInformation(77, null, 0, out size); // SystemModuleInformationEx
        var data = new byte[size + 65536];
        int status = NtQuerySystemInformation(77, data, data.Length, out size);
        if (status != 0) return "error: no list of drivers, status " + status.ToString("x");
        for (int at = 0; ; ) {
            string path = System.Text.Encoding.ASCII.GetString(data, at + 48, 256).Split('\0')[0];
            if (Path.GetFileName(path).StartsWith("btrfs", StringComparison.OrdinalIgnoreCase))
                return Describe(path, BitConverter.ToUInt32(data, at + 304));
            int next = BitConverter.ToUInt16(data, at);
            if (next == 0) return "error: no btrfs driver runs";
            at += next;
        }
    }

    // The file could have changed since the start, so its checksum must be the one that the kernel has in memory.
    static string Describe(string path, uint loaded) {
        path = path.Replace(@"\SystemRoot", Environment.GetEnvironmentVariable("windir")).Replace(@"\??\", "");
        byte[] file = File.ReadAllBytes(path);
        uint checksum = BitConverter.ToUInt32(file, BitConverter.ToInt32(file, 60) + 88);
        if (checksum == 0 || checksum != loaded)
            return "error: " + path + " is not the loaded driver: " + checksum.ToString("x") + ", in memory " + loaded.ToString("x");
        using (var sha = SHA256.Create())
            return "sha256 " + BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "").ToLower() + " " + path;
    }
}
