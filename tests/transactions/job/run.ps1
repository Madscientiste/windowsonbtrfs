# Changes files inside transactions and checks what a commit, a rollback and a dead program leave.
# With -Die it is the program that dies in the middle.
param([string]$Out, [string]$Die)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\Txf.cs"
if ($Die) { [Txf]::Die($Die); return }
$d = 'C:\lab\transactions'
if (Test-Path $d) { Remove-Item -Recurse -Force $d }
New-Item -ItemType Directory -Force $d | Out-Null
[Txf]::Progress = "$Out\progress.txt"
try { $text = [Txf]::Run($d, $MyInvocation.MyCommand.Path) } catch { $text = "FAIL  $($_.Exception.InnerException.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
# Nothing of an ended transaction may stay in the undo folders.
if (Test-Path 'C:\$Txf') { "undo folders left: $((cmd /c 'dir /a /b C:\$Txf' 2>&1 | Out-String).Trim())" | Out-File -Append -Encoding ascii "$Out\results.txt" }
