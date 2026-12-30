# Fills C: until Windows says it is full, checks that older files are intact, frees the space,
# and does the same check after a reboot. The filler is zeros, which QEMU does not store.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function Say($text) { "$(Get-Date -Format T)  $text" | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Free { [Math]::Round([IO.DriveInfo]::new('C').AvailableFreeSpace / 1MB) }
function Check($name, $ok, $text) { "$(if ($ok) { 'PASS' } else { 'FAIL' })  $name  $text" | Out-File -Append -Encoding ascii "$Out\results.txt" }
# Returns the error, or nothing.
function Try-Write($name) {
    try { [IO.File]::WriteAllBytes("C:\lab\$name", (New-Object byte[] 1MB)) } catch { "$_" }
}
function Check-Write($name) { $wrong = Try-Write $name; Check "write $name" (-not $wrong) $wrong }
function Check-Old($when) { Check "older file intact $when" ((Get-FileHash $old).Hash -eq (Get-Content "$job\hash.txt")) }
$old = 'C:\lab\old.bin'
if (Test-Path "$job\hash.txt") {
    Say "after the reboot: $(Free) MB free"
    Check-Old 'after the reboot'
    Check-Write 'after-reboot.bin'
    return
}
$buf = New-Object byte[] 50000000
[Random]::new(1).NextBytes($buf)
[IO.File]::WriteAllBytes($old, $buf)
(Get-FileHash $old).Hash | Set-Content "$job\hash.txt"
Say "start: $(Free) MB free"
$zero = New-Object byte[] 16MB
$total = 0; $n = @(Get-ChildItem C:\lab\fill-*.bin).Count; $full = $false
while (-not $full) {
    $f = [IO.File]::Create("C:\lab\fill-$n.bin", 1)
    try { for ($i = 0; $i -lt 256; $i++) { $f.Write($zero, 0, $zero.Length); $total += 16 } }
    catch { $full = $true; Say "after $total MB: $_"; Check 'Windows says that the disk is full' ("$_" -match 'not enough space') }
    try { $f.Close() } catch { Say "close: $_" }
    $n++
}
Say "full: $(Free) MB free"
Say "while-full.bin (1 MB): $(Try-Write 'while-full.bin')"
Check-Old 'on the full disk'
$wrong = $null
try { Remove-Item C:\lab\fill-*.bin } catch { $wrong = $_ }
Check 'delete' (-not $wrong) $wrong
Start-Sleep 40
Say "after the delete: $(Free) MB free"
Check-Write 'after-delete.bin'
New-Item "$job\reboot" | Out-Null
