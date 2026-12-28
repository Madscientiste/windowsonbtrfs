# Turns Windows' page file on or off from the next start on. The driver can't move a page file, so a
# shrink needs it off, as wob-resize says. Hibernation goes off too, for the same reason.
param([bool]$On)
$ErrorActionPreference = 'Stop'
$cs = Get-CimInstance Win32_ComputerSystem
Set-CimInstance -InputObject $cs -Property @{ AutomaticManagedPagefile = $On }
if (-not $On) {
    Get-CimInstance Win32_PageFileSetting | Remove-CimInstance
    powercfg /h off
}
