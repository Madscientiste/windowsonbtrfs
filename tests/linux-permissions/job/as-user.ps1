# Runs as a normal Windows user, and tells what that user can do with the files of Linux.
param([string]$Name)
$d = 'C:\lab\linux'
$lines = foreach ($f in 'private.txt', 'group.txt', 'public.txt', 'private-folder\inside.txt', 'private-folder\public\deep.txt', 'root-only.txt') {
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
