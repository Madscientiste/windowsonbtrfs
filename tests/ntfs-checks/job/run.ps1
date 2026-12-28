# Runs checks.ps1, which test.sh makes from system/driver/ntfs-checks.toml.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$log = "$Out\results.txt"
$script:failed = 0
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; "PASS  $name" | Out-File -Append -Encoding ascii $log }
    catch { $script:failed++; "FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" | Out-File -Append -Encoding ascii $log }
}
function Need($ok, $why) { if (-not $ok) { throw $why } }
function Run($file, [string[]]$arguments) {
    $ErrorActionPreference = 'Continue'
    $text = & $file @arguments 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "exit $LASTEXITCODE $text" }
    $text
}
$d = 'C:\lab\ntfs-checks'
New-Item -ItemType Directory -Force $d | Out-Null
Set-Location $d
# PowerShell is not on the list. Its own stack holds no listed file, so it must hear the true name.
Check 'other programs get the true name' {
    $name = [IO.DriveInfo]::new('C').DriveFormat
    $driver = (Get-CimInstance Win32_SystemDriver -Filter "Name='btrfs'").State
    $true_name = if ($driver -eq 'Running') { 'Btrfs' } else { 'NTFS' }
    Need ($name -eq $true_name) "PowerShell hears $name"
}
. "$job\checks.ps1"
Set-Location C:\
if ($script:failed) { throw "$script:failed checks failed" }
