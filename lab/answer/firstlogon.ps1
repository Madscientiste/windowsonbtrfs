# Runs once, at the first logon after Windows Setup. Prepares the VM for tests, installs
# the job runner, then shuts down: the host takes that as "install finished".
$ErrorActionPreference = 'Stop'
$answer = (Get-Volume | Where-Object FileSystemLabel -eq 'LABANSWER').DriveLetter + ':'
New-Item -ItemType Directory -Force C:\lab | Out-Null
Start-Transcript C:\lab\firstlogon.log

# Fast Startup leaves NTFS half-mounted, which breaks offline conversion to btrfs.
powercfg /hibernate off
powercfg /change standby-timeout-ac 0
powercfg /change monitor-timeout-ac 0

Copy-Item "$answer\lab-runner.ps1" C:\lab\lab-runner.ps1 -Force
$action = New-ScheduledTaskAction -Execute 'powershell.exe' `
    -Argument '-NoProfile -ExecutionPolicy Bypass -File C:\lab\lab-runner.ps1'
$trigger = New-ScheduledTaskTrigger -AtLogOn -User 'lab'
$principal = New-ScheduledTaskPrincipal -UserId 'lab' -RunLevel Highest -LogonType Interactive
Register-ScheduledTask -TaskName 'lab-runner' -Action $action -Trigger $trigger -Principal $principal -Force | Out-Null

Get-ComputerInfo -Property OsName, OsVersion, OsBuildNumber | Format-List | Out-File C:\lab\os.txt
Stop-Transcript
Stop-Computer -Force
