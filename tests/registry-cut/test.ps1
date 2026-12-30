# Rewrites a big value in the SYSTEM hive and flushes the key, again and again, until the power goes.
# After the cut, Windows must read the last value that it had called safe, or a newer one, and whole.
# WAIT=40 waits 40 s longer before each cut. By then Windows has the changes in its log and copies them into the
# registry file, so the start after the cut needs the boot loader to replay the log.
$key = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey('SYSTEM\CurrentControlSet\Control\LabRegistryCut')

# The value is one number repeated, so a value made of two numbers is torn.
function Change {
    $first = $Round * 100000 + 1
    for ($n = $first; ; $n++) {
        # Two sizes, like the two versions of Windows' licence policy.
        $length = if ($n % 2) { 72784 } else { 72400 }
        $bytes = New-Object byte[] $length
        $number = [BitConverter]::GetBytes([uint32]$n)
        for ($i = 0; $i -lt $length; $i += 4) { [Array]::Copy($number, 0, $bytes, $i, 4) }
        $key.SetValue('Big', $bytes, [Microsoft.Win32.RegistryValueKind]::Binary)
        $key.Flush()
        Safe $n
        if ($n -eq $first) { Ready }
        Start-Sleep -Milliseconds 300
    }
}

function Check {
    $safe = [uint32](Get-Safe | Select-Object -Last 1)
    $bytes = $key.GetValue('Big')
    $found = @(for ($i = 0; $i -le $bytes.Length - 4; $i += 4) { [BitConverter]::ToUInt32($bytes, $i) }) | Group-Object
    $said = "value $safe was safe, Windows reads $(@($found | ForEach-Object { "$($_.Count) times $($_.Name)" }) -join ', ')"
    if (@($found).Count -eq 1 -and [uint32]$found.Name -ge $safe) { Pass $said } else { Fail $said }
}

function Clean { [Microsoft.Win32.Registry]::LocalMachine.DeleteSubKey('SYSTEM\CurrentControlSet\Control\LabRegistryCut') }
