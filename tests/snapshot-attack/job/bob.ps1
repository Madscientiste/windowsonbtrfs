# The normal user "bob". Each step is a script block, so run.ps1 can start one and wait for it.
param([string]$Step, [string]$At)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$PSScriptRoot\btrfs.cs"

# A subvolume that looks like a snapshot of Windows. With a link in it, all in there is the real C:\Windows.
function Fake($Folder, $Name, [switch]$Link, [switch]$Mark) {
    New-Item -ItemType Directory -Force $Folder | Out-Null
    [Btrfs]::Subvolume($Folder, $Name)
    if ($Mark) { 'x' | Set-Content "$Folder\$Name\deleted-by-wob-snapshot" }
    if ($Link) {
        New-Item -ItemType Junction "$Folder\$Name\Windows" -Target C:\Windows | Out-Null
        return
    }
    New-Item -ItemType Directory "$Folder\$Name\Windows\System32" | Out-Null
    'x' | Set-Content "$Folder\$Name\Windows\System32\ntoskrnl.exe"
}

switch ($Step) {
    'link' { Fake $At 'Planted' -Link }
    'fakes' {
        Fake "$At\Daily" '2020-01-01 00.00' -Link -Mark
        foreach ($n in 1..9) {
            Fake "$At\Daily" "2031-01-0$n 00.00"
            [IO.File]::SetAttributes("$At\Daily\2031-01-0$n 00.00", 'Directory, ReadOnly')
        }
    }
    'leftover' {
        $worked = try { New-Item -ItemType Directory "$At\Windows" | Out-Null; $true } catch { $false }
        if ($worked) { throw 'bob can still put a Windows in it' }
    }
    # The folder was bob's own. Now bob can still read an old file, and nothing more.
    'locked' {
        $folder = Split-Path $At
        foreach ($bad in { Fake $folder 'Another' }, { New-Item -ItemType Directory "$folder\x" }, { Move-Item $At "$At x" }, { [IO.File]::OpenRead('C:\Windows\wob-snapshots.lock') }) {
            $worked = try { & $bad | Out-Null; $true } catch { $false }
            if ($worked) { throw "this worked: $bad" }
        }
        [IO.File]::ReadAllText("$At\bob\bob.ps1").Length
        [IO.File]::ReadAllText("$At\Windows\win.ini").Length
    }
    'mark' { 'x' | Set-Content "$(New-Item -ItemType Directory "$At\deleted-by-wob-snapshot\deeper")\file.txt" }
    'full-link' {
        New-Item -ItemType Junction "$At\full" -Target C:\victim | Out-Null
        [Btrfs]::FileIn("$At\full", 'inside.txt')
    }
    'many' {
        New-Item -ItemType Directory "$At\a-many", "$At\z-last" | Out-Null
        foreach ($n in 1..20000) { [IO.File]::WriteAllText("$At\a-many\$n.txt", 'x') }
    }
    # The deletion has read this folder when the first file is gone. Then z-last becomes a link to files of others.
    'swap' {
        while ([IO.File]::Exists("$At\a-many\1.txt")) { Start-Sleep -Milliseconds 5 }
        [IO.Directory]::Delete("$At\z-last")
        New-Item -ItemType Junction "$At\z-last" -Target C:\victim | Out-Null
        $left = @([IO.Directory]::GetFiles("$At\a-many")).Count
        if (!$left) { throw 'too late: the deletion was done already' }
        "$left files were left"
    }
}
"$Step done"
