# SysMain, the service that preloads programs, stops with error 1168 when its list of volumes lacks C:.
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
function Status { "$((Get-Service SysMain).Status) $((sc.exe query SysMain | Select-String 'WIN32_EXIT_CODE') -replace '\s+', ' ')" }
Add-Type -Path "$job\Volumes.cs"

Check 'the volume list has C:' {
    $missing = [Volumes]::Report($false)
    Need (-not $missing) $missing
}
# Windows starts SysMain by itself after boot. That first start is the one that failed every time on btrfs.
Check 'SysMain runs after boot' {
    $deadline = (Get-Date).AddMinutes(2)
    while ((Get-Service SysMain).Status -eq 'StartPending' -and (Get-Date) -lt $deadline) { Start-Sleep 2 }
    Start-Sleep 20
    Need ((Get-Service SysMain).Status -eq 'Running') "SysMain: $(Status)"
}
foreach ($round in 1..5) {
    Check "SysMain runs after restart $round" {
        Stop-Service SysMain -Force
        Start-Service SysMain
        Start-Sleep 20
        Need ((Get-Service SysMain).Status -eq 'Running') "SysMain: $(Status)"
    }
}
[Volumes]::Report($true) | Out-File -Encoding ascii "$Out\volumes.txt"
if ($script:failed) { throw "$script:failed checks failed" }
