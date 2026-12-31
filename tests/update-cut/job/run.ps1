# mode.txt says what this start is for: "setup", "update" or "check".
param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
$tool = "$folder\wob-update.exe"
$port = New-Object IO.Ports.SerialPort 'COM1'
$port.Open()
switch (Get-Content "$job\mode.txt") {
    'setup' {
        New-Item -ItemType Directory $folder | Out-Null
        Copy-Item "$job\old\*.exe" $folder
        Copy-Item (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\btrfs).ImagePath.Replace('system32', 'C:\Windows\System32') "$Out\btrfs.sys"
    }
    'update' {
        Remove-Item "$job\ready.txt" -ErrorAction SilentlyContinue
        Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File $job\server.ps1" -WindowStyle Hidden
        foreach ($i in 1..60) { if (!(Test-Path "$job\ready.txt")) { Start-Sleep 1 } }
        Tool check | Out-Null
        & $tool install 0.2.0 | ForEach-Object {
            if ($_ -match '"install"') { $port.WriteLine('START update 0') }
            if ($_ -match '"installed"') { $port.WriteLine('ACK update 1') }
            if ($_ -match '"error"') { $port.WriteLine($_) }
        }
        Start-Sleep 600
    }
    'check' {
        $now = Tool settings
        $files = @('wob-manager.exe', 'wob-setup.exe', 'wob-snapshot.exe', 'wob-update.exe' | ForEach-Object {
                (Get-FileHash "$folder\$_").Hash -eq (Get-FileHash "$job\releases\v0.2.0\$_").Hash
            })
        "driver=$($now.driver) version=$($now.version) new=$(@($files -eq $true).Count) restart=$($now.restart)" | Set-Content "$Out\cut.txt" -Encoding ascii
    }
}
