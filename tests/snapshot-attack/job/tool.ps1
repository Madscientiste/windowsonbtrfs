# What the tests of the snapshot program share. Load it with a dot.
$ErrorActionPreference = 'Stop'
$job = $PSScriptRoot
$folder = 'C:\Program Files\Windows on btrfs'
$tool = "$folder\wob-snapshot.exe"
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Check($what, $ok) { Say "$(if ($ok) { 'ok' } else { 'FAIL' }): $what" }
# Runs the tool. The last JSON line says how it ended.
function Tool {
    $lines = @(& $tool --json @args)
    if (!$lines) { return $null }
    $last = $lines[-1] | ConvertFrom-Json
    if ($last.event -eq 'error') { Say "it said: $($last.message)" }
    $last
}
