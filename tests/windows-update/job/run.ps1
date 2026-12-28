# Installs the monthly Windows update from the DVD, restarts, then checks what is left.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$log = "$Out\results.txt"
function Say($text) { "$(Get-Date -Format HH:mm:ss)  $text" | Out-File -Append -Encoding ascii $log }
function Build { $v = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'; "$($v.CurrentBuild).$($v.UBR)" }
function Dism([string[]]$arguments, $name) {
    $ErrorActionPreference = 'Continue'
    & dism.exe /online /english @arguments 2>&1 | Out-File -Encoding ascii "$Out\$name.txt"
    $script:code = $LASTEXITCODE
    Say "$name exit $code"
}
function KeepLogs($n) {
    Compress-Archive -Force "$Out\logs-$n.zip" -Path $(foreach ($f in 'CBS\CBS.log', 'DISM\dism.log') {
        # Windows still holds these files open, so read them shared.
        $to = "$env:TEMP\$(Split-Path -Leaf $f)"
        $in = [IO.File]::Open("C:\Windows\Logs\$f", 'Open', 'Read', 'ReadWrite, Delete'); $o = [IO.File]::Create($to)
        $in.CopyTo($o); $in.Close(); $o.Close(); $to
    })
}
# The boot files on the EFI partition: an update may put Microsoft's boot manager back in front.
function BootFiles($n) {
    mountvol S: /S
    Get-ChildItem -Recurse -File S:\ -Include *.efi | Get-FileHash | Format-Table Hash, Path -AutoSize | Out-File -Width 200 "$Out\boot-files-$n.txt"
    mountvol S: /D
    bcdedit /enum firmware | Out-File "$Out\boot-entries-$n.txt"
}

if (-not (Test-Path "$job\second.txt")) {
    Say "build before: $(Build)"
    BootFiles before
    $dvd = (Get-Volume | Where-Object FileSystemLabel -eq 'UPDATE').DriveLetter
    $msu = Get-ChildItem "${dvd}:\*.msu" | Sort-Object Length | Select-Object -Last 1
    Say "installing $($msu.Name)"
    Dism @('/add-package', "/packagepath:$($msu.FullName)", '/norestart') 'install'
    KeepLogs 1
    if ($code -notin 0, 3010) { throw "the update was refused: exit $code" }
    New-Item "$job\second.txt" | Out-Null
    New-Item "$job\reboot" | Out-Null
    return
}

Say "build after: $(Build)"
BootFiles after
Dism @('/get-packages', '/format:table') 'packages'
Dism @('/cleanup-image', '/scanhealth') 'scanhealth'
$ErrorActionPreference = 'Continue'
((sfc /verifyonly 2>&1 | Out-String) -replace "`0", '') -replace '(?s).*100% complete\.', '' | Out-File -Encoding ascii "$Out\sfc.txt"
Say "sfc exit $LASTEXITCODE"
Get-WinEvent -FilterHashtable @{LogName = 'System'; Level = 1, 2 } -MaxEvents 60 -ErrorAction SilentlyContinue |
    Format-Table TimeCreated, ProviderName, Id, Message -Wrap | Out-File -Width 200 "$Out\system-errors.txt"
KeepLogs 2
