# The first start grows C:, and the host cuts the power. A start after a cut finishes the grow.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = $PSScriptRoot
. "$job\content.ps1"
$resize = "$job\wob-resize.exe"
$dir = 'C:\wobt\grow'
if (!(Test-Path "$job\after-cut.txt")) {
    New-Item -ItemType Directory -Force $dir | Out-Null
    WriteLarge $dir
    $port = New-Object IO.Ports.SerialPort 'COM1'
    $port.Open()
    & $resize grow C: --json | ForEach-Object {
        if ($_ -match 'The old partition table is saved') { $port.WriteLine('START grow 0') }
        if ($_ -match '"done"') { $port.WriteLine('ACK grow 1') }
        if ($_ -match '"error"') { $port.WriteLine($_) }
    }
    Start-Sleep 600
    return
}
$bad = @(BadLarge $dir).Count
& $resize grow C: --json | Out-File -Encoding ascii "$Out\grow.txt"
$code = $LASTEXITCODE
$s = & $resize show C: --json | ConvertFrom-Json
"bad=$bad exit=$code file-system=$($s.file_system) partition=$($s.partition.size) free=$($s.free_after)" | Set-Content "$Out\after.txt" -Encoding ascii
