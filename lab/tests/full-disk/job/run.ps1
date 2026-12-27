# Fills C: until Windows says it is full, checks that older files are intact, frees the space,
# and does the same check after a reboot. The filler is zeros, which QEMU does not store.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function Say($text) { "$(Get-Date -Format T)  $text" | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Free { [Math]::Round([IO.DriveInfo]::new('C').AvailableFreeSpace / 1MB) }
function Try-Write($name) {
    try { [IO.File]::WriteAllBytes("C:\lab\$name", (New-Object byte[] 1MB)); Say "$name (1 MB): written" }
    catch { Say "$name (1 MB): $($_.Exception.InnerException.Message)" }
}
$old = 'C:\lab\old.bin'
if (Test-Path "$job\hash.txt") {
    Say "after the reboot: $(Free) MB free, older file intact: $((Get-FileHash $old).Hash -eq (Get-Content "$job\hash.txt"))"
    Try-Write 'after-reboot.bin'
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
    catch { $full = $true; Say "after $total MB: $($_.Exception.InnerException.Message)" }
    try { $f.Close() } catch { Say "close: $_" }
    $n++
}
Say "full: $(Free) MB free"
Try-Write 'while-full.bin'
Say "older file intact: $((Get-FileHash $old).Hash -eq (Get-Content "$job\hash.txt"))"
try { Remove-Item C:\lab\fill-*.bin; Say 'delete: ok' } catch { Say "delete: $_" }
Start-Sleep 40
Say "after the delete: $(Free) MB free"
Try-Write 'after-delete.bin'
New-Item "$job\reboot" | Out-Null
