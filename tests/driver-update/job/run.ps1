# See test.sh. Each start of Windows does the next step. Every line of log.txt is compared with expected.txt.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$files = 'C:\lab\driver-update'
$key = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs'
$step = 1 + [int](Get-Content "$job\step.txt" -ErrorAction SilentlyContinue)
Set-Content "$job\step.txt" $step
Add-Type -Path "$job\loaded-driver.cs"

function Say($line) {
    Add-Content "$Out\log.txt" "${step}: $line" -Encoding Ascii
    # Hibernation does not save what Windows still holds back for this disk.
    Write-VolumeCache $Out.Substring(0, 1)
}
function Loaded { ([LoadedDriver]::Report() -split ' ')[1, 2] }
# The two drivers have other names and checksums in each run.
function Plain($text) {
    foreach ($driver in 'old', 'new') {
        $sum, $name = Get-Content "$job\$driver.txt" -ErrorAction SilentlyContinue
        if ($sum) { $text = $text -replace $sum, $driver -replace [regex]::Escape($name), "$($driver.ToUpper()).sys" }
    }
    $text
}
function Runs {
    $sum, $path = Loaded
    $previous = (Get-ItemProperty $key).PreviousImagePath
    Say (Plain "runs the $sum driver from $(Split-Path -Leaf $path), the way back is $(if ($previous) { Split-Path -Leaf $previous } else { 'none' })")
}
function Update($folder, [string[]]$options = @()) {
    $before = (Get-ItemProperty $key).ImagePath
    $said = (& powershell -NoProfile -ExecutionPolicy Bypass -File "$job\$folder\update.ps1" @options) -join ' '
    Say (Plain "$("$folder\update.ps1 $options".Trim()): $said")
    if ($said -like 'STOPPED*' -and (Get-ItemProperty $key).ImagePath -ne $before) { Say 'FAIL: it changed the driver anyway' }
}
function Save {
    $n = 1 + @(Get-ChildItem $files -ErrorAction SilentlyContinue).Count
    New-Item -ItemType Directory -Force $files | Out-Null
    $bytes = New-Object byte[] 30000000
    [Random]::new($n).NextBytes($bytes)
    [IO.File]::WriteAllBytes("$files\$n.bin", $bytes)
    # On the job disk, because the driver under test can't damage that one.
    Add-Content "$job\sums.txt" "$n.bin $((Get-FileHash "$files\$n.bin").Hash)"
}
function Check {
    $sums = @(Get-Content "$job\sums.txt")
    $whole = @($sums | Where-Object { $name, $sum = $_ -split ' '; (Get-FileHash "$files\$name" -ErrorAction SilentlyContinue).Hash -eq $sum })
    Say "$($whole.Count) of $($sums.Count) files are whole"
}
# Another program that has the file open for as long as it runs. It asks for no right, so it is in nobody's way.
function Hold($name) {
    Add-Type -Namespace Lab -Name Files -MemberDefinition '[DllImport("kernel32", CharSet = CharSet.Unicode)] public static extern IntPtr CreateFileW(string path, int access, int share, IntPtr rights, int how, int flags, IntPtr template);'
    if ([Lab.Files]::CreateFileW("C:\Windows\System32\drivers\$name", 0, 7, [IntPtr]::Zero, 3, 0, [IntPtr]::Zero) -eq -1) { throw "$name does not open" }
}
function Hibernate {
    powercfg /h on
    powercfg /h /type full
    Say 'hibernates'
    Write-VolumeCache C
    $before = Get-Date
    shutdown /h
    # shutdown /h can return before Windows goes down. The host keeps the VM off for over a minute.
    while (((Get-Date) - $before).TotalSeconds -lt 60) { Start-Sleep 1 }
    Say 'woke up'
}

if ($step -eq 1) {
    $sum, $path = Loaded
    Set-Content "$job\old.txt" $sum, (Split-Path -Leaf $path)
    Copy-Item $path "$Out\old.sys"
}
Runs
if ($step -gt 1) { Check }
switch ($step) {
    1 { Update script '-Undo'; Save }
    2 {
        Update damaged
        Update changed
        Update stranger
        Update new '-From', ('0' * 64)
        $sum, $null = Get-Content "$job\old.txt"
        Update new '-From', $sum
        Update new
        Update third
    }
    3 {
        Save
        Update new
        Hibernate
        Runs
        Check
        Save
        # Windows still holds the new driver open for the second update.
        Update new '-Undo'
        Update new
        Update new '-Undo'
    }
    4 {
        Save
        Update new
        # As after a later update that stopped half way.
        Set-Content 'C:\Windows\System32\drivers\btrfs-update.sha256' "$('0' * 64)  $((Get-Content "$job\new.txt")[1])", "$('0' * 64)  third.sys"
        Update new '-Undo'
    }
    5 { Update new }
    6 { Save }
    7 { Update new; Update new '-Undo'; Update new }
    8 {
        Hold (Get-Content "$job\new.txt")[1]
        $port = New-Object System.IO.Ports.SerialPort COM1, 115200
        $port.Open()
        Update new
        $port.WriteLine('CUT')
        Start-Sleep 600
    }
    9 { Save }
    10 { Save; Update new '-Undo' }
}
