# Prints two results of real-computer.ps1 side by side, and marks what became more than 10 percent slower.
# Usage: powershell -ExecutionPolicy Bypass -File compare.ps1 OLD.json NEW.json
param([Parameter(Mandatory)][string]$Old, [Parameter(Mandatory)][string]$New)
$ErrorActionPreference = 'Stop'
$a, $b = $Old, $New | ForEach-Object { Get-Content -Raw -LiteralPath $_ -Encoding UTF8 | ConvertFrom-Json }
$line = '{0,-34} {1,-26} {2,-26} {3}'
$line -f '', 'OLD', 'NEW', ''
foreach ($what in 'system', 'disk', 'date', 'windows', 'plugged_in', 'memory_integrity') { ($line -f $what, $a.$what, $b.$what, '').TrimEnd() }
''
foreach ($what in 'disk', 'plugged_in', 'memory_integrity') {
    if ($null -ne $a.$what -and $null -ne $b.$what -and $a.$what -ne $b.$what) { "WARNING: $what is not the same in both. That alone can change the speed a lot, so don't trust this comparison." }
}
foreach ($name in @($a.results.PSObject.Properties.Name) + @($b.results.PSObject.Properties.Name) | Select-Object -Unique) {
    $before, $now = $a.results.$name, $b.results.$name
    if (!$before -or !$now) { $line -f $name, $before, $now, 'only in one of them'; continue }
    # Speed after against before, also where less time is better.
    $speed = if ($name -like '*(ms)') { $before / $now } else { $now / $before }
    $line -f $name, $before, $now, "$([math]::Round($speed * 100)) % of the old speed$(if ($speed -lt 0.9) { '   SLOWER' })"
}
