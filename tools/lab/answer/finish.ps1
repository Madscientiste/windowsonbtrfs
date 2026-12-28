# Runs as SYSTEM at boot once Windows Setup has copied it (see specialize.ps1). Waits for
# "lab" to reach the desktop, prepares the VM for tests, installs the job runner, reports to
# the host over the serial port, then shuts down.
$ErrorActionPreference = 'Stop'
Start-Transcript -Append C:\lab\finish.log

function Send-Host($lines) {
    $port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
    $port.Open()
    # The firmware may have left the cursor in the middle of a line.
    $port.Write("`n" + ($lines -join "`n") + "`n")
    $port.BaseStream.Flush()
    Start-Sleep 2
    $port.Close()
}

try {
    # Setup reboots and logs its own temporary accounts on, so wait for lab's own desktop.
    while (-not (Get-Process explorer -IncludeUserName -ErrorAction SilentlyContinue |
            Where-Object UserName -like '*\lab')) { Start-Sleep 5 }

    # The job runner and the tests need admin rights, so don't hand over a VM without them.
    $sid = (Get-LocalUser lab).SID
    if (-not (Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object SID -eq $sid)) {
        throw 'Windows Setup did not make lab an administrator'
    }
    # The default 42-day expiry would stop the automatic logon.
    Set-LocalUser lab -PasswordNeverExpires $true

    # Fast Startup leaves NTFS half-mounted, which breaks offline conversion to btrfs. It also turns
    # each shutdown into a hibernation, and Linux could then change the disk under the saved session.
    $power = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power'
    (Get-ItemProperty $power).HiberbootEnabled | Set-Content C:\lab\fast-startup.txt # for tests/install
    powercfg /hibernate off
    Set-ItemProperty $power HiberbootEnabled 0
    powercfg /change standby-timeout-ac 0
    powercfg /change monitor-timeout-ac 0

    $action = New-ScheduledTaskAction -Execute 'powershell.exe' `
        -Argument '-NoProfile -ExecutionPolicy Bypass -File C:\lab\lab-runner.ps1'
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User 'lab'
    $principal = New-ScheduledTaskPrincipal -UserId 'lab' -RunLevel Highest -LogonType Interactive
    Register-ScheduledTask -TaskName 'lab-runner' -Action $action -Trigger $trigger -Principal $principal -Force | Out-Null

    $os = Get-ComputerInfo -Property OsName, OsVersion, OsBuildNumber
    Unregister-ScheduledTask -TaskName 'lab-finish' -Confirm:$false
    Send-Host "LAB-OS OsName: $($os.OsName)", "LAB-OS OsVersion: $($os.OsVersion)", "LAB-OS OsBuildNumber: $($os.OsBuildNumber)"
} catch {
    $_ | Out-String | Write-Output
    Send-Host "LAB-ERROR $_"
}
Stop-Transcript
Stop-Computer -Force
