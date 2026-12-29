# Four starts: turn the Windows part on, install WSL and Docker, use Docker, and use both again after a restart.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:WSL_UTF8 = 1
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$files = (Get-Volume | Where-Object FileSystemLabel -eq 'WSLFILES').DriveLetter + ':'
$wsl = 'C:\Program Files\WSL\wsl.exe'
$docker = 'C:\Program Files\Docker\Docker\resources\bin\docker.exe'
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200
$port.Open()

function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt"; $port.Write("`n$text`n") }
function Shot($name) { $port.Write("`nSHOT $name`n"); Start-Sleep 4 }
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
# Runs a program and gives its text back. Its errors are text too, and only its exit code decides.
function Run($program) {
    $ErrorActionPreference = 'Continue'
    $text = & $program @args 2>&1 | ForEach-Object { "$_" }
    $text | Out-File -Append -Encoding ascii "$Out\programs.txt"
    if ($LASTEXITCODE) { throw "exit $LASTEXITCODE`: $($text | Select-Object -Last 3)" }
    $text
}
function Install($file, $arguments) {
    $p = Start-Process $file $arguments -PassThru
    if (!$p.WaitForExit(900000)) { throw 'still installing after 15 minutes' }
    if ($p.ExitCode -notin 0, 3010) { throw "the installer ended with $($p.ExitCode)" }
}
# --exec: with --, another shell in Linux would change the command first.
function Linux($command) { Run $wsl -d Ubuntu -u root --exec sh -c $command }
function Start-Docker {
    Start-Process 'C:\Program Files\Docker\Docker\Docker Desktop.exe'
    $end = (Get-Date).AddMinutes(8)
    while ((Get-Date) -lt $end) {
        # "docker info" also succeeds while the server is still starting.
        $version = try { Run $docker version --format '{{.Server.Version}}' } catch { '' }
        if ("$version" -match '^\d+\.') { return $version }
        Start-Sleep 3
    }
    throw 'Docker did not start in 8 minutes'
}

$start = [int](Get-Content "$job\start.txt" -ErrorAction SilentlyContinue) + 1
$start | Set-Content "$job\start.txt"
Say "start $start"
switch ($start) {
    1 {
        # The lab's network never answers a name lookup, and Docker's service then waits about 30 of its 45 seconds.
        # Without a network card the lookup fails at once, as on a computer that is offline.
        Get-NetAdapter -Physical | Disable-NetAdapter -Confirm:$false
        Step 'turn on virtual machines' {
            Enable-WindowsOptionalFeature -Online -NoRestart -FeatureName VirtualMachinePlatform | Out-Null
        }
    }
    2 {
        Step 'install WSL' { Install msiexec.exe "/i $files\wsl.msi /qn /norestart"; Run $wsl --version | Select-Object -First 1 }
        New-Item -ItemType Directory C:\wsl | Out-Null # WSL only makes the last folder of a path
        Step 'add Ubuntu' { Run $wsl --import Ubuntu C:\wsl\ubuntu "$files\ubuntu.wsl" --version 2 | Out-Null }
        Step 'start Linux' { Linux 'uname -r' }
        Step 'Linux writes 1 GB safely' {
            Linux 'dd if=/dev/urandom of=/root/big bs=1M count=1024 conv=fsync 2>&1 | tail -1; sha256sum /root/big > /root/big.sum'
        }
        Step 'Linux makes 20,000 small files' {
            Linux 'mkdir /root/small; cd /root/small; for i in $(seq 20000); do echo $i > $i; done; sync; ls | wc -l'
        }
        Step 'Linux writes on C:' {
            Linux 'echo from-linux > /mnt/c/lab/from-linux.txt' | Out-Null
            if ((Get-Content C:\lab\from-linux.txt) -ne 'from-linux') { throw 'Windows does not see the file' }
        }
        # With the metadata option, WSL keeps a Linux owner and mode on C:. The driver follows Linux's rules for them.
        $mount = "mountpoint -q /mnt/m || { mkdir -p /mnt/m && mount -t drvfs 'C:\' /mnt/m -o metadata; }"
        Step 'chmod on C: with metadata' {
            $mode = Linux "$mount && touch /mnt/m/lab/wsl-mode.txt && chmod 640 /mnt/m/lab/wsl-mode.txt && stat -c %a /mnt/m/lab/wsl-mode.txt"
            if ("$mode" -ne '640') { throw "the mode is $mode" }
            $mode
        }
        # Root in WSL 2 is the Windows account to the driver. It gives the file away only if that account may.
        Step 'chown on C: with metadata' {
            Linux "$mount && { chown 1000:1000 /mnt/m/lab/wsl-mode.txt 2>&1 || true; } && stat -c 'owner %u:%g' /mnt/m/lab/wsl-mode.txt"
        }
        Step 'install Docker Desktop' {
            Install "$files\docker-desktop.exe" 'install --quiet --accept-license --backend=wsl-2 --always-run-service'
        }
    }
    3 {
        Step 'start Docker' { Start-Docker }
        Step 'load an image' { Run $docker load -i "$files\images.tar" }
        Step 'run a container' { Run $docker run --rm alpine:3.22 cat /etc/alpine-release }
        Step 'a container writes in a volume' {
            Run $docker run --rm -v data:/data alpine:3.22 sh -c 'dd if=/dev/urandom of=/data/big bs=1M count=512 conv=fsync; cd /data; sha256sum big > big.sum'
        }
        Shot 'docker'
    }
    4 {
        Step 'Linux files after two restarts' { Linux 'sha256sum -c /root/big.sum && [ $(ls /root/small | wc -l) = 20000 ] && echo same' }
        Step 'start Docker again' { Start-Docker }
        Step 'the volume after a restart' { Run $docker run --rm -v data:/data alpine:3.22 sh -c 'cd /data && sha256sum -c big.sum' }
        Get-ChildItem C:\wsl, "$env:LOCALAPPDATA\Docker" -Recurse -Filter *.vhdx -ErrorAction SilentlyContinue |
            ForEach-Object { Say "$($_.FullName) $([int]($_.Length / 1MB)) MB" }
        Say 'finished'
        return
    }
}
New-Item -ItemType File "$job\reboot" | Out-Null
