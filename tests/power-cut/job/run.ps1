# One round of the power-cut test (see test.sh). First checks every file that earlier rounds
# wrote, then writes new ones until the host stops the VM. A file's number decides its content.
# "ACK n" goes to the host once Windows says that file n is safely on the disk.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$round = [int](Get-Content "$job\round.txt")
$dir = 'C:\lab\cut'
New-Item -ItemType Directory -Force $dir | Out-Null
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.NewLine = "`n"
$port.Open()
$port.WriteLine('')
function Content($n) {
    $r = [Random]::new($n)
    $b = New-Object byte[] ($r.Next(1, 400) * 1000)
    $r.NextBytes($b)
    , $b
}
$sha = [Security.Cryptography.SHA256]::Create()
foreach ($f in Get-ChildItem $dir -Filter 'a*.bin') {
    $n = [int]$f.BaseName.Substring(1)
    try { $same = [BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($f.FullName))) -eq [BitConverter]::ToString($sha.ComputeHash((Content $n))) }
    catch { $same = $false }
    $port.WriteLine("CHECK $n $(if ($same) { 'ok' } else { 'bad' })")
}
$port.WriteLine('CHECK-DONE')
if (Test-Path "$job\last.txt") { $port.Close(); return }
for ($n = $round * 100000; ; $n++) {
    $b = Content $n
    # Programs have two ways to ask for a safe save: a flush at the end, or a write-through file.
    if ($n % 2) {
        $f = [IO.File]::Create("$dir\a$n.bin")
        $f.Write($b, 0, $b.Length)
        $f.Flush($true)
    } else {
        # With plain strings, 'WriteThrough' would pick another constructor, and mean "asynchronous".
        $f = [IO.FileStream]::new("$dir\a$n.bin", [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None, 4096, [IO.FileOptions]::WriteThrough)
        $f.Write($b, 0, $b.Length)
    }
    $f.Close()
    $port.WriteLine("ACK $n")
    # Changes nobody waits for, so the cut lands in the middle of work on folders too.
    [IO.File]::WriteAllBytes("$dir\u$n.tmp", $b)
    [IO.File]::Move("$dir\u$n.tmp", "$dir\u$n.moved")
    if ([IO.File]::Exists("$dir\u$($n - 3).moved")) { [IO.File]::Delete("$dir\u$($n - 3).moved") }
}
