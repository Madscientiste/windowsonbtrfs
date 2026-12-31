# Runs script.ps1 of `wob try`, and gives it a few functions. apps/wob/src/commands/try_script.rs makes the folder.
# After a restart or a power cut, the script runs again from its first line, and $Start is one higher.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = $PSScriptRoot
$output = New-Object IO.StreamWriter "$Out\output.txt", $true
$output.AutoFlush = $true
function Tell($what, $text) { $output.WriteLine("$what $text") }
. "$job\words.ps1"

function Save-Job { Write-VolumeCache $Out.Substring(0, 1) }
# The host only hears what comes over the serial port.
function Ask-Host($what) {
    Save-Job
    $port = New-Object System.IO.Ports.SerialPort COM1, 115200
    $port.Open()
    $port.Write("`nWOB TRY $what`n")
    $port.BaseStream.Flush()
    $port.Close()
}
function Restart {
    New-Item -Force "$job\reboot" | Out-Null
    throw 'wob try restarts Windows'
}
# What Windows did not write yet on its own disk is lost.
function Cut-Power {
    Ask-Host CUT-POWER
    Start-Sleep 120
    throw 'the host did not cut the power'
}
# Windows goes on after this line, unless it refuses to wake up: then the script starts again.
function Hibernate {
    powercfg /hibernate on
    if ($LASTEXITCODE) { throw 'Windows has no room to hibernate' }
    powercfg /hibernate /type full
    $wakes = @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Power-Troubleshooter'; Id = 1; StartTime = Get-Date }
    Ask-Host HIBERNATE
    shutdown /h
    if ($LASTEXITCODE) { throw 'Windows does not hibernate' }
    for ($i = 0; $i -lt 300; $i++) {
        Start-Sleep 1
        if (Get-WinEvent -FilterHashtable $wakes -ErrorAction SilentlyContinue) { return }
    }
    throw 'Windows did not hibernate within 5 minutes'
}
# Runs the block as a normal user without admin rights, and returns what it prints. It can't see the variables outside.
function As-User([scriptblock]$block) {
    $dir = 'C:\lab\as-user'
    $password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
    if (-not (Get-LocalUser stranger -ErrorAction SilentlyContinue)) {
        New-LocalUser stranger -Password $password | Out-Null
        Add-LocalGroupMember -SID S-1-5-32-545 -Member stranger
    }
    New-Item -ItemType Directory -Force $dir | Out-Null
    icacls $dir /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    $run = "`$ErrorActionPreference = 'Stop'`ntry { & { $block } *>&1 | Out-File $dir\said.txt } catch { `"`$_`" | Out-File $dir\error.txt }"
    [IO.File]::WriteAllText("$dir\run.ps1", $run, [Text.Encoding]::UTF8)
    Remove-Item "$dir\said.txt", "$dir\error.txt" -ErrorAction SilentlyContinue
    Start-Process powershell.exe -Credential (New-Object PSCredential 'stranger', $password) -WorkingDirectory C:\ -Wait `
        -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File $dir\run.ps1"
    if (Test-Path "$dir\said.txt") { Get-Content "$dir\said.txt" }
    if (Test-Path "$dir\error.txt") { throw "as a normal user: $(Get-Content -Raw "$dir\error.txt")" }
}

$Start = 1
if (Test-Path "$job\start.txt") { $Start += [int](Get-Content "$job\start.txt") }
Set-Content "$job\start.txt" $Start
Save-Job
try {
    & "$job\script.ps1" *>&1 | Out-String -Width 160 -Stream | ForEach-Object { $output.WriteLine($_) }
} catch {
    if (Test-Path "$job\reboot") { return }
    $output.WriteLine("error: $_")
    throw
} finally {
    $output.Close()
    if (-not (Test-Path "$job\reboot")) { Ask-Host END }
}
