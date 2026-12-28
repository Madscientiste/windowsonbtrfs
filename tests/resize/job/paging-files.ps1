# Turns on or off, from the next start on, the files Windows writes as memory: the page file, the
# hibernation file and the files of memory dumps. The driver can't move them, so a shrink needs them
# off, as wob-resize says. "On" brings back Windows' usual settings.
param([bool]$On)
$ErrorActionPreference = 'Stop'
$cs = Get-CimInstance Win32_ComputerSystem
Set-CimInstance -InputObject $cs -Property @{ AutomaticManagedPagefile = $On }
$dumps = 'HKLM:\SYSTEM\CurrentControlSet\Control\CrashControl'
Set-ItemProperty $dumps CrashDumpEnabled $(if ($On) { 7 } else { 0 })
Set-ItemProperty $dumps EnableLogFile ([int]$On)
if (-not $On) {
    Get-CimInstance Win32_PageFileSetting | Remove-CimInstance
    powercfg /h off
}
