param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$folder = 'C:\Program Files\Windows on btrfs'
$tool = "$folder\snapshot.exe"
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Check($what, $ok) { Say "$(if ($ok) { 'ok' } else { 'FAIL' }): $what" }
function Tool {
    $lines = @(& $tool --json @args)
    if (!$lines) { return $null }
    $last = $lines[-1] | ConvertFrom-Json
    if ($last.event -eq 'error') { Say "it said: $($last.message)" }
    $last
}
# Starts a step of bob.ps1 as bob. Await waits for its end.
function Bob($step, $at) {
    # The password of an account that only lives in this VM.
    $password = (New-Object Net.NetworkCredential('bob', 'Lab-pass-1')).SecurePassword
    $user = New-Object Management.Automation.PSCredential('bob', $password)
    $line = "powershell -NoProfile -ExecutionPolicy Bypass -File C:\bob\bob.ps1 $step `"$at`" > C:\bob\$step.txt 2>&1"
    Set-Content "C:\bob\$step.cmd" "@$line" -Encoding ascii
    Start-Process cmd.exe "/c C:\bob\$step.cmd" -Credential $user -WorkingDirectory C:\bob -PassThru -WindowStyle Hidden
}
function Await($step, $process) {
    $process.WaitForExit(240000) | Out-Null
    $said = Get-Content "C:\bob\$step.txt"
    Check "bob: $step" ($said -contains "$step done")
    if ($said -notcontains "$step done") { $said | ForEach-Object { Say "  $_" } }
}
function Bob-Now($step, $at) { Await $step (Bob $step $at) }

try {
    New-Item -ItemType Directory $folder, C:\bob | Out-Null
    Copy-Item "$job\bob.ps1", "$job\btrfs.cs" C:\bob
    icacls C:\bob /grant 'Users:(OI)(CI)M' | Out-Null
    net user bob 'Lab-pass-1' /add | Out-Null
    Copy-Item "$job\snapshot.exe" $tool

    # Bob is the first one to make the folder for the snapshots.
    Bob-Now 'link' 'C:\Snapshots'
    $real = Tool take 'Real'
    Check 'a real snapshot is taken' ($real.event -eq 'taken')
    $names = (Tool list).snapshots.name
    Check 'the list has the real one' (@($names) -match 'Real$')
    Check 'the list has nothing that leads out through a link' ($names -notcontains 'Planted')
} catch {
    Check "$_ $($_.ScriptStackTrace)" $false
}
Say 'all done'
