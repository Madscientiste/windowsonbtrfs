# First start: takes a few snapshots, then breaks this Windows so it can't start any more.
# Later starts: says which state this Windows is in (see test.sh).
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
if (Test-Path "$job\started.txt") {
    Say "state: $(Get-Content C:\lab\state.txt)"
    Say "drivers: $(Test-Path C:\Windows\System32\drivers\disk.sys)"
    Say "root: $((Get-Item C:\ -Force).Attributes)"
    'changed in the copy' | Set-Content C:\lab\state.txt
    Say "write: $(Get-Content C:\lab\state.txt)"
    # only the first time a snapshot runs
    if (!(Test-Path "$job\kept.txt")) {
        'x' | Set-Content "$job\kept.txt"
        Say "keep: $(& "$job\snapshot.exe" --keep)"
    }
    return
}
'x' | Set-Content "$job\started.txt"
'before' | Set-Content C:\lab\state.txt
function Snapshot {
    $name = & "$job\snapshot.exe" @args
    if ($LASTEXITCODE) { throw 'no snapshot' }
    Say $name
}
$day = Get-Date
foreach ($s in @(-9, '21.05', 'First start'), @(-3, '09.12', 'Before the graphics driver'), @(-1, '18.30', 'Daily')) {
    Snapshot -n "$($day.AddDays($s[0]).ToString('yyyy-MM-dd')) $($s[1]) $($s[2])"
}
Snapshot 'Before breaking Windows'
'after' | Set-Content C:\lab\state.txt
# As if an update had gone wrong: files that every start needs are gone.
foreach ($f in 'drivers\disk.sys', 'drivers\partmgr.sys', 'ntdll.dll') {
    $p = "C:\Windows\System32\$f"
    takeown /f $p | Out-Null
    icacls $p /grant '*S-1-5-32-544:F' | Out-Null
    Rename-Item $p "$p.broken"
}
Say 'broken'
