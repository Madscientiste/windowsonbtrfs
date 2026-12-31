# What a test could leave behind. Windows changes its own folders all the time, so those are not in the list.
# It reads folders and the registry itself, because Get-ScheduledTask alone takes half a minute.

# Windows installs OneDrive some minutes after the first sign-in, whatever runs then.
$ownWork = 'OneDrive'

# The folders of the tests don't count: they stay, so that the disk check sees their files too.
function Get-State([string[]]$names) {
    $ErrorActionPreference = 'SilentlyContinue' # some folders are closed to everybody
    $skip = $names | ForEach-Object { "C:\lab\$_" }
    $state = New-Object 'Collections.Generic.HashSet[string]'
    function Add($kind, $items) { foreach ($item in $items) { if ($item -and $item -notmatch $ownWork) { [void]$state.Add("$kind $item") } } }
    Add 'file' (Get-ChildItem -Force 'C:\', 'C:\Program Files', 'C:\Program Files (x86)', 'C:\ProgramData', 'C:\Users').FullName
    $top = Get-ChildItem -Force 'C:\lab' | Where-Object { $skip -notcontains $_.FullName }
    Add 'file' $top.FullName
    Add 'file' ($top | Where-Object PSIsContainer | Get-ChildItem -Force -Recurse).FullName
    Add 'file' (Get-ChildItem -Force -Recurse "$HOME\Desktop", "$HOME\Documents", "$HOME\Downloads").FullName
    Add 'user' (Get-LocalUser).Name
    Add 'service' ((Get-ChildItem HKLM:\SYSTEM\CurrentControlSet\Services).PSChildName | Where-Object { $_ -notmatch '_[0-9a-f]{4,}$' }) # each sign-in has its own
    Add 'task' (Get-ChildItem -Force "$env:SystemRoot\System32\Tasks" | Where-Object Name -ne 'Microsoft' | Get-ChildItem -Force -Recurse).FullName
    Add 'program' (Get-ChildItem HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall, HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall).PSChildName
    Add 'app' (Get-AppxPackage).PackageFullName
    foreach ($key in 'SYSTEM\CurrentControlSet\Services\btrfs', 'SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock') {
        $path = $null
        foreach ($line in cmd /c "reg query HKLM\$key /s 2>nul") {
            if ($line -match '^HKEY') { $path = $line } elseif ($line.Trim()) { Add 'setting' "$path $($line.Trim())" }
        }
    }
    if (-not $state.Count) { $ErrorActionPreference = 'Stop'; throw 'the state of Windows is empty' }
    , $state
}
function Compare-State($before, $after) {
    foreach ($item in $after) { if (-not $before.Contains($item)) { "$item is new" } }
    foreach ($item in $before) { if (-not $after.Contains($item)) { "$item is gone" } }
}
