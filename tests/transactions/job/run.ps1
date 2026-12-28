# Changes files inside transactions and checks what a commit, a rollback and a dead program leave.
# With -Die it is the program that dies in the middle.
param([string]$Out, [string]$Die)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\Txf.cs"
if ($Die) { [Txf]::Die($Die); return }
$d = 'C:\lab\transactions'
# The undo folders in C:\$Txf, without the ones that a stopped rollback is expected to leave.
function Left($expected) {
    if (-not (Test-Path 'C:\$Txf')) { return }
    $names = @(cmd /c 'dir /a /b C:\$Txf 2>nul' | Where-Object { $_ -and $expected -notcontains "C:\`$Txf\$_" })
    "undo folders left: $($names -join ' ')"
}
if (Test-Path "$job\second.txt") {
    # The second start of Windows, which the first one asked for after it left stopped rollbacks.
    try { $text = [Txf]::AfterRestart($d) } catch { $text = "FAIL  after a restart: $($_.Exception.InnerException.Message)" }
    $text | Out-File -Encoding ascii "$Out\results2.txt"
    Left @() | Out-File -Append -Encoding ascii "$Out\results2.txt"
    return
}
if (Test-Path $d) { Remove-Item -Recurse -Force $d }
New-Item -ItemType Directory -Force $d | Out-Null
[Txf]::Progress = "$Out\progress.txt"
try { $text = [Txf]::Run($d, $MyInvocation.MyCommand.Path) } catch { $text = "FAIL  $($_.Exception.InnerException.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
# Nothing of an ended transaction may stay in the undo folders.
$stopped = @([Txf]::Restart | ForEach-Object { $_.Split('|')[1] })
Left $stopped | Out-File -Append -Encoding ascii "$Out\results.txt"
if ($stopped) {
    [Txf]::Restart | Out-File -Encoding ascii "$d\restart.txt"
    # The lab's runner restarts Windows for the file "reboot", and then runs this script again.
    'x' | Out-File -Encoding ascii "$job\second.txt"
    'x' | Out-File -Encoding ascii "$job\reboot"
}
