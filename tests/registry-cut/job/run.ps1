# One round of the registry-cut test (see test.sh). First reports the big value that earlier rounds wrote in the SYSTEM hive,
# then rewrites it and flushes the key, again and again, until the host stops the VM.
# The value is one number repeated, so a value made of two numbers is torn.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$round = [int](Get-Content "$job\round.txt")
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.NewLine = "`n"
$port.Open()
$port.WriteLine('')
$key = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey('SYSTEM\CurrentControlSet\Control\LabRegistryCut')
$v = $key.GetValue('Big')
if ($null -eq $v) { $port.WriteLine('VALUE none') } else {
    $counts = @{}
    for ($i = 0; $i -le $v.Length - 4; $i += 4) { $n = [BitConverter]::ToUInt32($v, $i); $counts[$n] = 1 + [int]$counts[$n] }
    $port.WriteLine("VALUE len $($v.Length) " + (($counts.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)x$($_.Value)" }) -join ' '))
}
$port.WriteLine('CHECK-DONE')
if (Test-Path "$job\last.txt") { $port.Close(); return }
for ($n = $round * 100000 + 1; ; $n++) {
    # Two sizes, like the two versions of Windows' licence policy.
    $len = if ($n % 2) { 72784 } else { 72400 }
    $b = New-Object byte[] $len
    $w = [BitConverter]::GetBytes([uint32]$n)
    for ($i = 0; $i -lt $len; $i += 4) { [Array]::Copy($w, 0, $b, $i, 4) }
    $key.SetValue('Big', $b, [Microsoft.Win32.RegistryValueKind]::Binary)
    $key.Flush()
    $port.WriteLine("ACK $n")
    Start-Sleep -Milliseconds 300
}
