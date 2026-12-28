param([string]$Out)
"start options: $((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions)" |
    Out-File -Encoding ascii "$Out\results.txt"
