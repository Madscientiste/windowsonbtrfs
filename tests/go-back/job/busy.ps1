# A program with unsaved work: it never lets Windows restart.
Add-Type -Path "$PSScriptRoot\firmware.cs"
Add-Type -AssemblyName System.Windows.Forms
[Firmware]::EndAt(0x200)
$window = New-Object Windows.Forms.Form -Property @{ Text = 'Unsaved work' }
$window.Add_FormClosing({ $_.Cancel = $_.CloseReason -eq 'WindowsShutDown' })
$window.ShowDialog() | Out-Null
