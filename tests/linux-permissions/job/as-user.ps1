# Runs as a normal Windows user, and tells what that user can do with the files of Linux.
param([string]$Name)
$d = 'C:\lab\linux'
# A program can open a file by its number, without the name of the folder.
Add-Type -Namespace L -Name N -MemberDefinition @'
[StructLayout(LayoutKind.Explicit, Size = 24)] public struct Number { [FieldOffset(0)] public uint Size; [FieldOffset(8)] public long Id; }
[StructLayout(LayoutKind.Sequential, Pack = 4)] public struct Info { public uint A; public long B, C, D; public uint E, F, G, H, IdHigh, IdLow; }
[DllImport("kernel32.dll")] public static extern Microsoft.Win32.SafeHandles.SafeFileHandle OpenFileById(Microsoft.Win32.SafeHandles.SafeFileHandle disk, ref Number id, uint access, uint share, IntPtr security, uint flags);
[DllImport("kernel32.dll")] public static extern bool GetFileInformationByHandle(Microsoft.Win32.SafeHandles.SafeFileHandle file, out Info info);
'@
$public = [IO.File]::Open("$d\public.txt", 'Open', 'Read', 'ReadWrite')
$info = New-Object L.N+Info
[void][L.N]::GetFileInformationByHandle($public.SafeFileHandle, [ref]$info)
$number = New-Object L.N+Number
$number.Size = 24
$number.Id = ([long]$info.IdHigh -shl 32) + $info.IdLow + [IO.File]::ReadAllText("$d\steps.txt")
$file = [L.N]::OpenFileById($public.SafeFileHandle, [ref]$number, 2147483648, 7, [IntPtr]::Zero, 0)
$lines = @(if ($file.IsInvalid) { "$Name by-number refused" } else { "$Name by-number $((New-Object IO.StreamReader (New-Object IO.FileStream $file, 'Read')).ReadLine())" })
$lines += foreach ($f in 'private.txt', 'group.txt', 'public.txt', 'private-folder\inside.txt', 'private-folder\public\deep.txt', 'root-only.txt') {
    $can = ''
    foreach ($try in @('r', 'Read'), @('w', 'Write')) {
        try { [IO.File]::Open("$d\$f", 'Open', $try[1], 'ReadWrite').Close(); $can += $try[0] } catch { $can += '-' }
    }
    "$Name $f $can"
}
$lines += try { "$Name list-private-folder $((Get-ChildItem "$d\private-folder" -ErrorAction Stop).Count)" } catch { "$Name list-private-folder refused" }
$lines += try { [IO.File]::WriteAllText("$d\shared\by-$Name.txt", 'new'); "$Name new-file made" } catch { "$Name new-file refused" }
if ($Name -eq 'linked') {
    $s = "$d\shared"
    # Three ways in which programs save a file.
    [IO.File]::WriteAllText("$s\new1", 'new'); [IO.File]::Replace("$s\new1", "$s\replace.txt", [NullString]::Value)
    Add-Type -Name M -Namespace L -MemberDefinition '[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool MoveFileEx(string a, string b, int f);'
    foreach ($n in 'rename', 'again', 'again') {
        [IO.File]::WriteAllText("$s\new2", 'new')
        if (-not [L.M]::MoveFileEx("$s\new2", "$s\$n.txt", 1)) { $lines += "$Name rename failed" }
    }
    [IO.File]::Delete("$s\delete.txt"); [IO.File]::WriteAllText("$s\delete.txt", 'new')
    [IO.File]::WriteAllText("$s\overwrite.txt", 'new')
}
[IO.File]::WriteAllLines("C:\lab\results\$Name.txt", [string[]]$lines)
