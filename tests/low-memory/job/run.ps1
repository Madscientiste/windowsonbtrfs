# Uses more memory than the VM has while files are saved. Windows must stay alive.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()
New-Item -ItemType Directory -Force C:\lab\low | Out-Null
Add-Type -Path "$job\LowMemory.cs"
$ram = [long]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1MB)
[LowMemory]::Run('C:\lab\low', [long]($ram * 1.3), [int](Get-Content "$job\seconds.txt"), [Action[string]] { param($t) $port.Write("`n$t`n") })
$port.Write("`nALIVE`n"); Start-Sleep 1
$port.Close()
