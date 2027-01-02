param([string]$Out)
"start options: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions)" |
    Out-File -Encoding ascii "$Out\results.txt"

"started from: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemBootDevice)" |
    Out-File -Append -Encoding ascii "$Out\results.txt"

"computer ID: $((Get-ItemProperty HKLM:\SYSTEM\HardwareConfig).LastConfig)" | Out-File -Append -Encoding ascii "$Out\results.txt"

# Windows only knows these when its boot loader hands over the firmware's table about the computer.
$system = 'HKLM:\HARDWARE\DESCRIPTION\System'
$key = Get-ItemProperty "$system\BIOS"
$table = Get-CimInstance -Namespace root\wmi MSSmBios_RawSMBiosTables
$bios, $board, $computer = 'BIOS', 'BaseBoard', 'ComputerSystem' | ForEach-Object { Get-CimInstance "Win32_$_" }
@(
    "registry: $($key.SystemManufacturer) $($key.SystemProductName) $($key.BIOSVersion) $($key.BaseBoardProduct)"
    "programs: $($computer.Manufacturer) $($computer.Model) $($bios.Name) $($board.Product)"
    "BIOS version: $((Get-ItemProperty $system).SystemBiosVersion)"
    "table: $($table.Size) bytes, version $($table.SmbiosMajorVersion).$($table.SmbiosMinorVersion)"
) | Out-File -Append -Encoding ascii "$Out\results.txt"
