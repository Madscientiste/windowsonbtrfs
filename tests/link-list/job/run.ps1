# Compares the volume's hidden list of links with a walk through all folders.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$d = 'C:\lab\links'
New-Item -ItemType Directory -Force "$d\target" | Out-Null
'x' | Set-Content "$d\target\f.txt"
1..300 | ForEach-Object { New-Item -ItemType Junction "$d\j$_" -Target "$d\target" | Out-Null; New-Item -ItemType SymbolicLink "$d\s$_" -Target "$d\target\f.txt" | Out-Null }
Add-Type -Path "$job\Links.cs"
$text = try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $list = [Links]::All('C:')
    $ms = $clock.ElapsedMilliseconds
    $list | Out-File -Encoding utf8 "$Out\list.txt"
    # Only the links that both ways can see: the walk can't enter some system folders.
    $walk = cmd /c 'dir C:\ /AL /S /B 2>nul' | Sort-Object
    $walk | Out-File -Encoding utf8 "$Out\walk.txt"
    $paths = New-Object 'Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    # Windows makes and removes links during the walk, so a link may be in either list.
    foreach ($line in $list + [Links]::All('C:')) { $paths.Add($line.Substring(9)) | Out-Null }
    # The walk also goes through links to folders. The list knows those files by their real path only.
    function Behind-Link($path) {
        for ($p = Split-Path $path; $p; $p = Split-Path $p) { if ([IO.File]::GetAttributes($p) -band 1024) { return $true } }
        $false
    }
    $missing = @($walk | Where-Object { -not $paths.Contains($_) -and -not (Behind-Link $_) })
    if ($missing.Count) { "FAIL $($missing.Count) links are not in the list, such as $($missing[0])" } else { "PASS $($list.Count) links listed in $ms ms, $($walk.Count) of them also found by walking" }
} catch { "FAIL $($_.Exception.Message)" }
$text | Out-File -Encoding ascii "$Out\results.txt"
if (@($text) -match '^FAIL') { throw ($text -join '; ') }
