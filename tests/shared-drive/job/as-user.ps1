# One turn of Windows on the shared drive, as the account linked to uid 1000. Its results go to C:\lab\results.
param([int]$Round, [string]$D)
$ErrorActionPreference = 'Stop'
$results = "C:\lab\results\round$Round.txt"
function Say($line) { Add-Content $results $line }
function Fail($what) { Say "FAIL: $what" }

function Listing {
    Get-ChildItem -LiteralPath $D -Recurse -File -Force -ErrorAction SilentlyContinue | Where-Object {
        -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
        $_.FullName -notmatch '^.:\\(check|churn|sleep|System Volume Information|\$RECYCLE\.BIN)\\'
    } | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.FullName.Substring(3).Replace('\', '/')
    }
}
function Random-File($path, $size) {
    $buf = New-Object byte[] $size
    [Random]::new($size).NextBytes($buf)
    [IO.File]::WriteAllBytes($path, $buf)
}
function Write-At($path, $offset, $text) {
    $f = [IO.File]::Open($path, 'Open', 'ReadWrite')
    $f.Position = $offset
    $b = [Text.Encoding]::ASCII.GetBytes($text)
    $f.Write($b, 0, $b.Length)
    $f.Close()
}

try {
    $expected = [IO.File]::ReadAllLines("$D\check\expected.sha256") | Where-Object { $_ }
    $actual = @(Listing)
    $diff = Compare-Object -CaseSensitive $expected $actual
    if ($diff) { $diff | Select-Object -First 10 | ForEach-Object { Say "DIFF $($_.SideIndicator) $($_.InputObject)" }; Fail 'the files differ from what Linux left' }
    else { Say "VERIFY same $($actual.Count) files" }
    $song = (Get-FileHash -LiteralPath "$D\work\linux\link-to-song").Hash -eq (Get-FileHash -LiteralPath "$D\music\song.txt").Hash
    if (-not $song) { Fail 'the symbolic link of Linux does not lead to its file' }

    if ($Round -eq 1) {
        $w = "$D\work\win"
        New-Item -ItemType Directory $w | Out-Null
        Set-Content "$w\notes.txt" 'notes from Windows'
        Random-File "$w\4k.bin" 4096
        Random-File "$w\big.bin" 67108864
        Set-Content "$w\$('c' * 230)" 'a long name'
        Set-Content "$w\caf$([char]0xE9)-$([char]0x6F22).txt" 'unicode'
        New-Item -ItemType HardLink -Path "$w\4k-link.bin" -Target "$w\4k.bin" | Out-Null
        Add-Content "$D\work\linux\notes.txt" 'Windows was here'
        Write-At "$D\work\linux\nocow.bin" 1000000 'changed in place by Windows'
        Write-At "$D\work\linux\sparse.bin" 52428800 'in the middle of a hole'
        Add-Content "$D\music\song.txt" 'one more line from Windows'
        Rename-Item "$D\work\linux\rename-me.txt" 'renamed-by-windows.txt'
        Remove-Item "$D\work\linux\delete-me.txt"
        try { Set-Content "$D\snap-ro\new.txt" 'x'; Fail 'Windows wrote into a read-only snapshot' } catch { Say 'SNAPSHOT refused a write' }
    } else {
        $w = "$D\work\win"
        $f = [IO.File]::Open("$w\big.bin", 'Append')
        $f.Write((New-Object byte[] 1048576), 0, 1048576)
        $f.Close()
        Rename-Item "$w\notes.txt" 'notes-2.txt'
        Remove-Item "$w\4k.bin"
        Add-Content "$D\linux-new\small.txt" 'and seen by Windows after it woke up'
        Set-Content "$w\after-sleep.txt" 'made after waking up'
    }
    $lines = @(Listing)
    [IO.File]::WriteAllText("$D\check\expected.sha256", ($lines -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
    Say "WROTE $($lines.Count) files"
} catch {
    Fail "$_"
}
