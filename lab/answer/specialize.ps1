# Runs as SYSTEM during Windows Setup, before any user exists. Copies the lab scripts to
# C:\lab and registers finish.ps1 to run as SYSTEM at the next boots, so the end of the
# install does not depend on the rights of the account that Setup creates.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force C:\lab | Out-Null
Start-Transcript C:\lab\specialize.log
Copy-Item "$PSScriptRoot\finish.ps1", "$PSScriptRoot\lab-runner.ps1" C:\lab -Force
$action = New-ScheduledTaskAction -Execute 'powershell.exe' `
    -Argument '-NoProfile -ExecutionPolicy Bypass -File C:\lab\finish.ps1'
$principal = New-ScheduledTaskPrincipal -UserId 'S-1-5-18' -LogonType ServiceAccount -RunLevel Highest
Register-ScheduledTask -TaskName 'lab-finish' -Action $action -Principal $principal `
    -Trigger (New-ScheduledTaskTrigger -AtStartup) -Force | Out-Null
Stop-Transcript
