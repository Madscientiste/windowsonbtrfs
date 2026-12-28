# First start: downloads and installs three apps, and uses each one. Then Windows restarts, and they have to work again.
# Chrome and VS Code are driven through their debugging port, as a web page test does.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$proxy = '10.0.2.100:8080'
$chrome = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$code = 'C:\Program Files\Microsoft VS Code\Code.exe'
$vlc = 'C:\Program Files\VideoLAN\VLC\vlc.exe'
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()

function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt"; $port.Write("`n$text`n") }
# The host takes the picture, so it shows what is really on the screen.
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
    $p = Start-Process $file $arguments -PassThru
    if (!$p.WaitForExit(600000)) { throw 'still installing after 10 minutes' }
    if ($p.ExitCode) { throw "the installer ended with $($p.ExitCode)" }
}
# A damaged file has no valid signature.
function Check-Signature($file) {
    $s = Get-AuthenticodeSignature $file
    if ($s.Status -ne 'Valid') { throw "signature: $($s.Status)" }
    '{0:n0} MB' -f ((Get-Item $file).Length / 1MB)
}

# Opens the debugging connection of the first page of an app.
function Connect($number) {
    $page = Wait-For 90 'the app' { (Invoke-RestMethod "http://127.0.0.1:$number/json") | Where-Object type -eq 'page' | Select-Object -First 1 }
    $socket = New-Object Net.WebSockets.ClientWebSocket
    [void]$socket.ConnectAsync($page.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait(20000)
    $script:socket = $socket
}
function Ask($method, $params = @{}) {
    $id = ++$script:id
    $text = ConvertTo-Json -Compress -Depth 5 @{ id = $id; method = $method; params = $params }
    $bytes = New-Object ArraySegment[byte] (, [Text.Encoding]::UTF8.GetBytes($text))
    [void]$socket.SendAsync($bytes, 'Text', $true, [Threading.CancellationToken]::None).Wait(20000)
    while ($true) {
        $all = New-Object IO.MemoryStream
        do {
            $buffer = New-Object ArraySegment[byte] (, (New-Object byte[] 65536))
            $got = $socket.ReceiveAsync($buffer, [Threading.CancellationToken]::None)
            if (!$got.Wait(60000)) { throw "no answer to $method" }
            $all.Write($buffer.Array, 0, $got.Result.Count)
        } until ($got.Result.EndOfMessage)
        $answer = [Text.Encoding]::UTF8.GetString($all.ToArray()) | ConvertFrom-Json
        if ($answer.id -eq $id) {
            if ($answer.error) { throw "$method`: $($answer.error.message)" }
            return $answer.result
        }
    }
}
function Page($js) { (Ask 'Runtime.evaluate' @{ expression = $js; returnByValue = $true }).result.value }

function Open-Chrome {
    Start-Process $chrome '--remote-debugging-port=9222', '--user-data-dir=C:\lab\chrome', '--no-first-run',
        '--no-default-browser-check', '--do-not-de-elevate', '--start-maximized', 'about:blank'
    Connect 9222
}
function Visit($url, $text) {
    [void](Ask 'Page.navigate' @{ url = $url })
    [void](Wait-For 60 "$url" { (Page 'document.readyState') -eq 'complete' -and (Page 'location.href') -ne 'about:blank' -and (Page 'document.body.innerText') -match $text })
    Page 'document.title'
}
function Download($url, $file) {
    [void](Ask 'Browser.setDownloadBehavior' @{ behavior = 'allow'; downloadPath = 'C:\lab\downloads' })
    # Going to a file starts a download, and Chrome then says that it left the page.
    try { [void](Ask 'Page.navigate' @{ url = $url }) } catch { }
    [void](Wait-For 600 "the download of $file" { Test-Path "C:\lab\downloads\$file" })
}
function Close-App($name) {
    $script:socket = $null
    Get-Process $name -ErrorAction SilentlyContinue | ForEach-Object { [void]$_.CloseMainWindow() }
    try { [void](Wait-For 20 "$name to close" { !(Get-Process $name -ErrorAction SilentlyContinue) }) } catch {
        Say "note    $name did not close by itself"
        Get-Process $name -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep 2
    }
}

function Open-Code {
    Start-Process $code '--remote-debugging-port=9223', '--user-data-dir=C:\lab\code', '--disable-workspace-trust', 'C:\lab\project', 'C:\lab\project\note.txt'
    Connect 9223
    [void](Wait-For 90 'the editor' { Page "!!document.querySelector('.monaco-editor textarea, .monaco-editor .native-edit-context')" })
    Start-Sleep 3
}
function Write-Code($text) {
    Page "document.querySelector('.monaco-editor textarea, .monaco-editor .native-edit-context').focus()" | Out-Null
    [void](Ask 'Input.insertText' @{ text = $text })
    foreach ($type in 'rawKeyDown', 'keyUp') {
        [void](Ask 'Input.dispatchKeyEvent' @{ type = $type; modifiers = 2; key = 's'; code = 'KeyS'; windowsVirtualKeyCode = 83 })
    }
    [void](Wait-For 20 'the saved file' { (Get-Content -Raw C:\lab\project\note.txt) -match $text })
}

function Play($name) {
    Start-Process $vlc '--no-qt-privacy-ask', '--no-video-title-show', '--extraintf=rc', '--rc-host=127.0.0.1:4212', '--rc-quiet', "$job\video.mp4"
    $talk = Wait-For 60 'VLC' { New-Object Net.Sockets.TcpClient '127.0.0.1', 4212 }
    $stream = $talk.GetStream()
    $line = [Text.Encoding]::ASCII.GetBytes("stats`n")
    Start-Sleep 5
    Shot $name
    $stream.Write($line, 0, $line.Length)
    Start-Sleep 1
    $buffer = New-Object byte[] 65536
    $text = [Text.Encoding]::ASCII.GetString($buffer, 0, $stream.Read($buffer, 0, $buffer.Length))
    $talk.Close()
    $shown = if ($text -match 'frames displayed\s*:\s*(\d+)') { [int]$Matches[1] } else { 0 }
    $lost = if ($text -match 'frames lost\s*:\s*(\d+)') { [int]$Matches[1] } else { 0 }
    if ($shown -lt 100) { throw "only $shown pictures shown: $text" }
    Close-App vlc
    "$shown pictures shown, $lost lost"
}

if (!(Test-Path "$job\started.txt")) {
    'x' | Set-Content "$job\started.txt"
    # The only way out of this VM, see tools/lab/internet.py.
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
    Set-ItemProperty $key ProxyServer $proxy
    Set-ItemProperty $key ProxyOverride '<local>;127.0.0.1'
    Set-ItemProperty $key ProxyEnable 1 -Type DWord
    netsh winhttp set proxy $proxy '<local>' | Out-Null
    New-Item -ItemType Directory -Force C:\lab\downloads, C:\lab\project | Out-Null
    'First line' | Set-Content C:\lab\project\note.txt

    Step 'this computer is out of reach' {
        foreach ($address in Get-Content "$job\refused.txt") {
            $status = curl.exe -s -o NUL -m 20 -w '%{http_connect}' -x $proxy "https://$address/"
            if ($status -ne '403') { throw "$address answered $status" }
        }
        # and without the door
        $direct = curl.exe -s -o NUL -m 5 --noproxy '*' -w '%{http_code}' https://1.1.1.1/
        if ($direct -ne '000') { throw 'there is a second way out' }
    }
    Step 'Chrome: download' {
        curl.exe -sSfL -x $proxy -o C:\lab\downloads\chrome.msi https://dl.google.com/chrome/install/googlechromestandaloneenterprise64.msi
        if ($LASTEXITCODE) { throw "curl $LASTEXITCODE" }
        Check-Signature C:\lab\downloads\chrome.msi
    }
    Step 'Chrome: install' { Install msiexec '/i C:\lab\downloads\chrome.msi /qn /norestart'; (Get-Item $chrome).VersionInfo.ProductVersion }
    Step 'Chrome: start' { Open-Chrome }
    Step 'Chrome: mozilla.org' { Visit 'https://developer.mozilla.org/en-US/docs/Web/HTML' 'HTML'; Shot 'chrome-mozilla' }
    Step 'Chrome: microsoft.com' { Visit 'https://www.microsoft.com/' 'Microsoft' }
    Step 'Chrome: speed test' {
        Visit 'https://fast.com/' '\w' | Out-Null
        [void](Wait-For 90 'the result' { Page "!!document.querySelector('#speed-value.succeeded')" })
        Shot 'chrome-speed-test'
        Page "document.querySelector('#speed-value').textContent + ' ' + document.querySelector('#speed-units').textContent"
    }
    Step 'Chrome: download VLC' {
        Download 'https://get.videolan.org/vlc/3.0.24/win64/vlc-3.0.24-win64.exe' 'vlc-3.0.24-win64.exe'
        $hash = (Get-FileHash C:\lab\downloads\vlc-3.0.24-win64.exe).Hash
        if ($hash -ne 'd711e1e1fe52052748c39080c7dce63f6b7e4c315efedf1774a3f1957b782ff3') { throw "damaged: $hash" }
    }
    Step 'Chrome: download VS Code' {
        Download 'https://update.code.visualstudio.com/1.151.1/win32-x64/stable' 'VSCodeSetup-x64-1.151.1.exe'
        Check-Signature C:\lab\downloads\VSCodeSetup-x64-1.151.1.exe
    }
    Close-App chrome
    Step 'VS Code: install' { Install C:\lab\downloads\VSCodeSetup-x64-1.151.1.exe '/VERYSILENT /NORESTART /SUPPRESSMSGBOXES /MERGETASKS=!runcode' }
    Step 'VS Code: open a folder' { Open-Code }
    Step 'VS Code: edit and save' { Write-Code 'written before the restart '; Shot 'code' }
    Close-App Code
    Step 'VLC: install' { Install C:\lab\downloads\vlc-3.0.24-win64.exe '/L=1033 /S'; (Get-Item $vlc).VersionInfo.ProductVersion }
    Step 'VLC: play a video' { Play 'vlc' }
    'x' | Set-Content "$job\reboot"
    $port.Close()
    return
}

Step 'restart: Chrome' { Open-Chrome; Visit 'https://developer.mozilla.org/en-US/docs/Web/HTML' 'HTML'; Shot 'restart-chrome' }
Close-App chrome
Step 'restart: VS Code' {
    if ((Get-Content -Raw C:\lab\project\note.txt) -notmatch 'before the restart') { throw 'the saved text is gone' }
    Open-Code
    Write-Code 'written after the restart '
    Shot 'restart-code'
}
Close-App Code
Step 'restart: VLC' { Play 'restart-vlc' }
Step 'VLC: uninstall' {
    Install 'C:\Program Files\VideoLAN\VLC\uninstall.exe' '/S'
    [void](Wait-For 60 'its files to go' { !(Test-Path $vlc) })
}
Step 'no app crashed' {
    $crash = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error', 'Application Hang' } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match 'chrome|Code\.exe|vlc|msiexec' } | Select-Object -First 1
    if ($crash) { throw $crash.Message }
}
Say 'finished'
$port.Close()
