# Makes a file of 256 parts of 16 KB, all 'W'. The next time, says how many parts Linux made 'L'.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$file = 'C:\lab\linux.bin'
$port = New-Object System.IO.Ports.SerialPort COM1, 115200
$port.Open()
if (-not (Test-Path "$job\check.txt")) {
    New-Item -ItemType Directory -Force C:\lab | Out-Null
    $data = New-Object byte[] (256 * 16384)
    for ($i = 0; $i -lt $data.Length; $i++) { $data[$i] = 87 }
    [IO.File]::WriteAllBytes($file, $data)
    $port.Write("`nMADE`n")
} else {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($file))
    $new = 0; $old = 0; $wrong = 0
    for ($i = 0; $i -lt 256; $i++) {
        $part = $text.Substring($i * 16384, 16384)
        $want = if ($i % 4) { 'W' } else { 'L' }
        if ($part -cne ($want * 16384)) { $wrong++ } elseif ($i % 4) { $old++ } else { $new++ }
    }
    $port.Write("`nPARTS $new new, $old old, $wrong wrong`n")
}
$port.Close()
