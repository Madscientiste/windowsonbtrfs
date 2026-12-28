# One round of the power cut test for transactions (see test.sh). First checks the folders that
# the last round worked on, then starts new transactions until the host stops the VM.
# Each folder gets the same files, made safe on the disk, then one transaction changes them.
# A second thread saves the drive all the time, so the disk holds half of a transaction at the cut.
# Odd numbers cancel their transaction, even numbers confirm it.
# The first round is different: one transaction makes all its changes, they are saved, and it never
# ends. The host cuts the power then, so the next start has a whole transaction to undo.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\Txf.cs"
$round = [int](Get-Content "$job\round.txt")
$root = 'C:\lab\txcut'
New-Item -ItemType Directory -Force $root | Out-Null
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.NewLine = "`n"
$port.Open()
$port.WriteLine('')
# Asks Windows not to stop on its repair screen after a cut. The NTFS VM still does, after the second cut.
if ($round -eq 0) {
    foreach ($set in 'bootstatuspolicy IgnoreAllFailures', 'recoveryenabled No') { $port.WriteLine("BCD $set $(cmd /c "bcdedit /set {current} $set 2>&1")") }
}

# What a folder looks like before the changes, and after all of them.
$plain = "$root\plain"
if (Test-Path $plain) { Remove-Item -Recurse -Force $plain }
[Txf]::Seed($plain)
$before = [Txf]::State($plain, $false)
[Txf]::Change($plain, [IntPtr]::Zero)
$after = [Txf]::State($plain, $false)
Remove-Item -Recurse -Force $plain

# sets.txt comes from the host: the folders it saw start, and "done" for the ended transactions.
foreach ($line in @(Get-Content "$job\sets.txt" | Where-Object { $_ })) {
    $n, $ended = $line.Split(' ')
    $state = if (Test-Path "$root\s$n") { [Txf]::State("$root\s$n", $false) } else { 'missing' }
    $cancelled = [int]$n % 2
    $ok = if ($cancelled) { $state -eq $before }
          elseif ($ended -eq 'done') { $state -eq $after }
          else { $state -eq $before -or $state -eq $after }
    $port.WriteLine("CHECK $n $(if ($ok) { 'ok' } else { 'bad' })")
    if (-not $ok) { foreach ($l in $state.Split("`n")) { $port.WriteLine("STATE $n $l") } }
}
# Nothing of an ended transaction may stay in the undo folders.
if (Test-Path 'C:\$Txf') { foreach ($l in @(cmd /c 'dir /a /b C:\$Txf')) { $port.WriteLine("UNDO-LEFT $l") } }
$port.WriteLine('CHECK-DONE')
Get-ChildItem $root | Remove-Item -Recurse -Force
if (Test-Path "$job\last.txt") { $port.Close(); return }

if ($round -eq 0) {
    [Txf]::Seed("$root\s999")
    [Txf]::FlushDrive('C')
    $port.WriteLine('BEGIN 999')
    [Txf]::Hold("$root\s999", 'C')
    $port.WriteLine('HOLD')
    Start-Sleep 600
}
[Txf]::KeepFlushing('C')
for ($n = $round * 1000; ; $n++) {
    [Txf]::Seed("$root\s$n")
    [Txf]::FlushDrive('C')
    $port.WriteLine("BEGIN $n")
    [Txf]::Transact("$root\s$n", $n % 2 -eq 0)
    $port.WriteLine("DONE $n")
}
