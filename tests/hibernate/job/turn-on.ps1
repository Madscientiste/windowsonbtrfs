# Turns hibernation on, and returns once the setting is on the disk. snapshot-asleep uses it too.
powercfg /h on
if ($LASTEXITCODE) { throw 'powercfg /h on failed' }
powercfg /h /type full
# Windows saves a changed setting a little later, on NTFS too. Before that, a power cut turns hibernation off again,
# and a new snapshot has it off. Flush does nothing before a write through the same key.
$power = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Power', $true)
$power.SetValue('HibernateEnabled', 1, 'DWord')
$power.Flush()
