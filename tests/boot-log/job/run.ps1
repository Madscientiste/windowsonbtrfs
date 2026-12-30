param([string]$Out)
"$env:SystemDrive is $((Get-Volume -DriveLetter C).FileSystemType)" | Out-File -Encoding ascii -Append "$Out\results.txt"
Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-Kernel-General'; Id=12} -MaxEvents 3 |
    ForEach-Object { "Windows started at $($_.TimeCreated.ToString('s'))" } | Out-File -Encoding ascii -Append "$Out\results.txt"
