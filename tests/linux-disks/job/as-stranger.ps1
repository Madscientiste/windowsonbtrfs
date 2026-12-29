# Runs as an account that Linux does not know, and tells what it can do with Linux's files.
param([string]$Drive)
$d = "${Drive}:"
$lines = foreach ($f in 'home\shared\public.txt', 'home\ada\private.txt', 'home\ada\notes.txt', 'root\etc\shadow', 'root\etc\hostname') {
    "$f $(try { [IO.File]::ReadAllText("$d\$f").Trim() } catch { 'refused' })"
}
$lines += "list home\ada $(try { (Get-ChildItem "$d\home\ada" -ErrorAction Stop).Count } catch { 'refused' })"
$lines += "new file $(try { [IO.File]::WriteAllText("$d\home\shared\by-stranger.txt", 'x'); 'DONE' } catch { 'refused' })"
[IO.File]::WriteAllLines('C:\lab\results\stranger.txt', [string[]]$lines)
