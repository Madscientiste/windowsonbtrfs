# Turns on or off, from the next start on, the files Windows writes as memory: the page file, the
# hibernation file and the crash dump log (C:\DumpStack.log.tmp). The driver can't move them, so a
# shrink needs them off, as wob-resize says.
param([bool]$On)
$ErrorActionPreference = 'Stop'
$cs = Get-CimInstance Win32_ComputerSystem
Set-CimInstance -InputObject $cs -Property @{ AutomaticManagedPagefile = $On }
Set-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\CrashControl' EnableLogFile ([int]$On)
if (-not $On) {
    Get-CimInstance Win32_PageFileSetting | Remove-CimInstance
    powercfg /h off
}
