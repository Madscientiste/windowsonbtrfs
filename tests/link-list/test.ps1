# Compares the volume's hidden list of links with a walk through all folders.
Add-Type -Path "$PSScriptRoot\Links.cs"

# The walk also goes through links to folders. The list knows those files by their real path only.
function Behind-Link($path) {
    for ($p = Split-Path $path; $p; $p = Split-Path $p) { if ([IO.File]::GetAttributes($p) -band 1024) { return $true } }
    $false
}

function Change {
    New-Item -ItemType Directory "$Dir\target" | Out-Null
    'x' | Set-Content "$Dir\target\f.txt"
    foreach ($i in 1..300) {
        New-Item -ItemType Junction "$Dir\j$i" -Target "$Dir\target" | Out-Null
        New-Item -ItemType SymbolicLink "$Dir\s$i" -Target "$Dir\target\f.txt" | Out-Null
    }
}

function Check {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $list = [Links]::All('C:')
    Note "$($list.Count) links listed in $($clock.ElapsedMilliseconds) ms"
    # Only the links that both ways can see: the walk can't enter some system folders.
    $walk = @(cmd /c 'dir C:\ /AL /S /B 2>nul')
    $paths = New-Object 'Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    # Windows makes and removes links during the walk, so a link may be in either list.
    foreach ($line in $list + [Links]::All('C:')) { [void]$paths.Add($line.Substring(9)) }
    $missing = @($walk | Where-Object { -not $paths.Contains($_) -and -not (Behind-Link $_) })
    if ($walk.Count -lt 600) { Fail "the walk only found $($walk.Count) links" }
    elseif ($missing.Count) { Fail "$($missing.Count) links are not in the list, such as $($missing[0])" }
    else { Pass "all $($walk.Count) links of the walk are in the list" }
}
