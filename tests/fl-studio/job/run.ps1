# Installs the FL Studio trial from the internet, plays one of its demo songs and exports it, then again after a restart.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$proxy = '10.0.2.100:8080'
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()
Add-Type -AssemblyName System.Windows.Forms
$shell = New-Object -ComObject WScript.Shell

function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt"; $port.Write("`n$text`n") }
function Shot($name) { Start-Sleep 2; $port.Write("`nSHOT $name`n"); Start-Sleep 4 }
function Step($name, [scriptblock]$do) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        $note = & $do | Select-Object -Last 1
        Say ('ok      {0,-34} {1,6:n1} s  {2}' -f $name, $clock.Elapsed.TotalSeconds, $note)
    } catch {
        Say ('FAILED  {0,-34} {1}' -f $name, ("$_" -replace '\s+', ' '))
        Shot "failed-$($name -replace '\W+', '-')"
    }
}
function Wait-For([int]$seconds, [string]$what, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
        $r = try { & $test } catch { $null }
        if ($r) { return $r }
        Start-Sleep -Milliseconds 300
    }
    throw "waited $seconds s for $what"
}
function Install($file, $arguments) {
    $start = Get-Date
    $used = (Get-PSDrive C).Used
    $p = Start-Process $file $arguments -PassThru
    foreach ($i in 1..60) {
        if ($p.WaitForExit(20000)) { break }
        # Only a sign of life. It can fail on a file that the installer is replacing.
        try { Say ('note    {0:n0} s, {1:n0} MB used on C:' -f ((Get-Date) - $start).TotalSeconds, (((Get-PSDrive C).Used - $used) / 1MB)) } catch { }
    }
    if (!$p.HasExited) { Shot 'install-stuck'; throw 'still installing after 20 minutes' }
    # 1223 is "cancelled": FL Studio's silent installer ends with it, on NTFS too, after it installed everything.
    if ($p.ExitCode -notin 0, 1223) { throw "the installer ended with $($p.ExitCode)" }
}
function Check-Signature($file) {
    $s = Get-AuthenticodeSignature $file
    if ($s.Status -ne 'Valid') { throw "signature: $($s.Status)" }
    '{0:n0} MB' -f ((Get-Item $file).Length / 1MB)
}

function Find-Program { (Get-ChildItem 'C:\Program Files\Image-Line\FL Studio*\FL64.exe' -ErrorAction SilentlyContinue | Select-Object -First 1).FullName }
function Find-Song {
    Get-ChildItem (Join-Path (Split-Path (Find-Program)) 'Data') -Recurse -Filter *.flp | Where-Object FullName -match 'demo' |
        Sort-Object Length -Descending | Select-Object -First 1
}
function Play($name) {
    $song = Find-Song
    $app = Start-Process (Find-Program) ('"{0}"' -f $song.FullName) -PassThru
    [void](Wait-For 180 'the main window' { $app.Refresh(); $app.MainWindowHandle -ne 0 -and $app.MainWindowTitle })
    Start-Sleep 25
    Shot "$name-open"
    [void]$shell.AppActivate($app.Id)
    # The first key only closes the window with the words of the song.
    [System.Windows.Forms.SendKeys]::SendWait(' ')
    Start-Sleep 3
    [System.Windows.Forms.SendKeys]::SendWait(' ')
    $port.Write("`nPLAY`n")
    Start-Sleep 20
    Shot "$name-playing"
    $port.Write("`nSTOP`n")
    $app.Refresh()
    if ($app.HasExited) { throw "FL Studio stopped with $($app.ExitCode)" }
    if (!$app.Responding) { throw 'FL Studio hangs' }
    $title = $app.MainWindowTitle
    Stop-Process $app -Force
    $app.WaitForExit()
    "$($song.Name), window '$title'"
}
function Export($name) {
    $song = Find-Song
    Copy-Item $song.FullName "C:\lab\$name.flp"
    $app = Start-Process (Find-Program) "/R /Ewav `"C:\lab\$name.flp`"" -PassThru
    if (!$app.WaitForExit(400000)) { Shot "$name-stuck"; Stop-Process $app -Force; throw 'still exporting after 400 s' }
    $wav = Get-Item "C:\lab\$name.wav"
    if ($wav.Length -lt 1MB) { throw "only $($wav.Length) bytes" }
    '{0:n0} MB' -f ($wav.Length / 1MB)
}

if (!(Test-Path "$job\started.txt")) {
    'x' | Set-Content "$job\started.txt"
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
    Set-ItemProperty $key ProxyServer $proxy
    Set-ItemProperty $key ProxyEnable 1 -Type DWord
    New-Item -ItemType Directory -Force C:\lab\downloads | Out-Null
    Step 'sound card' {
        $card = Wait-For 60 'the driver of the sound card' { Get-CimInstance Win32_SoundDevice | Where-Object Status -eq 'OK' }
        $card.Name
    }
    # A VM that already has FL Studio skips this, to save 10 minutes.
    if (!(Find-Program)) {
        Step 'FL Studio: download' {
            curl.exe -sSfL --retry 8 --retry-all-errors --retry-delay 3 -x $proxy -o C:\lab\downloads\fl.exe https://support.image-line.com/redirect/flstudio_win_installer
            if ($LASTEXITCODE) { throw "curl $LASTEXITCODE" }
            Check-Signature C:\lab\downloads\fl.exe
        }
        Step 'FL Studio: install' { Install C:\lab\downloads\fl.exe '/S'; (Get-Item (Find-Program)).VersionInfo.ProductVersion }
    }
    Step 'FL Studio: play a demo song' { Play 'first' }
    Step 'FL Studio: export it' { Export 'first' }
    'x' | Set-Content "$job\reboot"
    $port.Close()
    return
}
Step 'restart: play it' { Play 'restart' }
Step 'restart: export it' { Export 'restart' }
Step 'no app crashed' {
    $crash = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error', 'Application Hang' } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match 'FL64|FL Studio|fl\.exe' } | Select-Object -First 1
    if ($crash) { throw $crash.Message }
}
Say 'finished'
$port.Close()
