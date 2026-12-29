# Windows' kernel keeps marks on files that programs must not be able to write.
# Code integrity keeps a file's signing level in one, and must lose it when the data changes, as on NTFS.
# test.sh runs this twice: before and after a restart. On btrfs, Linux changes files in between.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -Path "$job\Marks.cs"
function Say($text) { $port = New-Object System.IO.Ports.SerialPort COM1, 115200; $port.Open(); $port.Write("`n$text`n"); $port.Close() }
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; Say "MARKS PASS  $name" }
    catch { Say "MARKS FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" }
}
function Same($got, $want) { if ("$got" -ne "$want") { throw "got '$got', wanted '$want'" } }
function Has($path, $name) { [Marks]::List($path) -contains $name }

$btrfs = [bool](Get-Service btrfs -ErrorAction SilentlyContinue)
$dir = 'C:\wobt\marks'
$signed = 'C:\Windows\System32\where.exe'
$esb = '$KERNEL.PURGE.ESBCACHE'

# A copy of a file that Microsoft signed, with code integrity's mark on it.
function Signed($name) {
    $f = "$dir\$name"
    Copy-Item $signed $f -Force
    Same ([Marks]::Sign($f)) 'signed'
    if (-not (Has $f $esb)) { throw "no $esb after signing" }
    $f
}

if (Test-Path "$job\check.txt") {
    Say "MARKS after the restart"
    $before = Get-Content "$dir\before.txt"
    Check 'a mark stays after a restart' { Same ([Marks]::Level("$dir\lx-keep")) $before[0] }
    if ($btrfs) {
        Check 'a change made in Linux drops the mark' {
            Same ([Marks]::Level("$dir\lx-write")) 'none'
            Same (Has "$dir\lx-write" $esb) $false
        }
        Check 'a change made in Linux raises the number' { if ([Marks]::Number("$dir\lx-write") -le [long]$before[1]) { throw 'same number' } }
        Check 'a mark that Linux copied to another file is dropped' {
            Same ([Marks]::Level("$dir\lx-target")) 'none'
            Same (Has "$dir\lx-target" $esb) $false
        }
        Check 'a kernel mark that Linux put among the user marks is dropped' { Same (Has "$dir\lx-user" $esb) $false }
    }
    Say 'MARKS done'
    return
}

Say "MARKS file system $(if ($btrfs) { 'btrfs' } else { 'NTFS' })"
New-Item -ItemType Directory -Force $dir | Out-Null
$file = "$dir\plain"
'x' | Set-Content $file

Check 'a program can set its own mark' {
    Same ([Marks]::Set($file, 'WOB.OWN', 1)) '0x00000000'
    Same ([Marks]::List($file)) 'WOB.OWN'
}
Check 'a kernel mark from an administrator is dropped' {
    foreach ($name in '$Kernel.Wob', '$kernel.low', '$KERNEL.PURGE.WOB') { Same ([Marks]::Set($file, $name, 1)) '0x00000000' }
    Same ([Marks]::List($file)) 'WOB.OWN'
}
Check 'a kernel mark from a normal user is dropped' {
    $password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
    New-LocalUser marker -Password $password | Out-Null
    'x' | Set-Content "$dir\user"
    icacls "$dir\user" /grant 'marker:M' | Out-Null
    Copy-Item "$job\Marks.cs" C:\wobt\Marks.cs
    $script = "Add-Type -Path C:\wobt\Marks.cs; [Marks]::Set('$dir\user', '`$KERNEL.PURGE.WOB', 1) | Set-Content C:\wobt\user-said.txt"
    icacls C:\wobt /grant 'marker:M' | Out-Null
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
    Start-Process powershell.exe -Credential (New-Object PSCredential 'marker', $password) -WorkingDirectory C:\ -Wait -ArgumentList "-NoProfile -EncodedCommand $encoded"
    Same (Get-Content C:\wobt\user-said.txt) '0x00000000'
    Same ([Marks]::List("$dir\user")) ''
}
Check 'a kernel mark on a new file is dropped' {
    Same ([Marks]::Create("$dir\new", '$Kernel.Wob', 2)) '0x00000000'
    Same ([Marks]::List("$dir\new")) ''
}
Check 'a kernel mark on an emptied file is dropped' {
    Same ([Marks]::Create("$dir\new", '$Kernel.Wob', 5)) '0x00000000'
    Same ([Marks]::List("$dir\new")) ''
}
# The driver forgets a closed file after a flush, so the second look comes from the disk.
Check 'a mark given while emptying a file is saved' {
    [IO.File]::WriteAllText("$dir\emptied", '')
    Same ([Marks]::Create("$dir\emptied", 'WOB.NEW', 5)) '0x00000000'
    Same ([Marks]::List("$dir\emptied")) 'WOB.NEW'
    Write-VolumeCache C
    Start-Sleep 45
    Same ([Marks]::List("$dir\emptied")) 'WOB.NEW'
}
# NTFS takes 64 KB of marks on a file. btrfs saves them in one tree node, about 16 KB.
Check 'marks above what a file can hold together are refused' {
    $size = if ($btrfs) { 9000 } else { 40000 }
    [IO.File]::WriteAllText("$dir\large", '')
    Same ([Marks]::Set("$dir\large", 'WOB.A', $size)) '0x00000000'
    Same ([Marks]::Set("$dir\large", 'WOB.B', $size)) '0xC0000050'
    Same ([Marks]::List("$dir\large")) 'WOB.A'
}
Check 'Windows can ask if short names are made' {
    $ntfs = (Get-Volume C).FileSystemType -eq 'NTFS' -and -not $btrfs
    Same ([Marks]::ShortNames('C:\')) $ntfs
}

Check 'code integrity can mark a file' { $f = Signed 'signed'; if ([Marks]::Level($f) -notlike 'level *') { throw [Marks]::Level($f) } }
Check 'a copy has no kernel mark' {
    $f = Signed 'original'
    Copy-Item $f "$dir\copy"
    Same (Has "$dir\copy" $esb) $false
    Same ([Marks]::Level("$dir\copy")) 'none'
}
# What NTFS does, measured on the NTFS VM: the mark goes when the data or its size changes.
foreach ($change in 'append', 'same byte', 'grow', 'shrink', 'mapped', 'overwrite', 'zero', 'reparse', 'transaction') {
    Check "a mark goes after: $change" {
        $f = Signed "gone-$($change -replace ' ', '-')"
        [Marks]::Change($change, $f)
        Same ([Marks]::Level($f)) 'none'
        Same (Has $f $esb) $false
    }
}
foreach ($change in 'read', 'same size', 'sparse', 'stream', 'rename', 'hard link', 'attributes', 'times', 'security', 'own mark', 'cancelled transaction') {
    Check "a mark stays after: $change" {
        $f = Signed "kept-$($change -replace ' ', '-')"
        $level = [Marks]::Level($f)
        [Marks]::Change($change, $f)
        Same ([Marks]::Level($f)) $level
    }
}

Check 'the change journal answers on a file' {
    $j = ([Marks]::Journal("$dir\plain")) -split ' '
    Same $j[0] 80
    if ($j[1] -eq '0' -or [long]$j[3] -lt [long]$j[2]) { throw "$j" }
}
Check 'a change raises the number of a file' {
    $n = [Marks]::Number("$dir\plain")
    Add-Content "$dir\plain" 'more'
    if ([Marks]::Number("$dir\plain") -le $n) { throw "still $n" }
}
Check 'the record of version 2 names the file' { Same ([Marks]::Record("$dir\plain", 2)) "2 $([Marks]::FileId("$dir\plain")) plain" }
Check 'the record of version 3 names the file' { Same ((([Marks]::Record("$dir\plain", 3)) -split ' ')[0, 2] -join ' ') '3 plain' }
Check 'a close record gives a number that is not lower' {
    $n = [Marks]::Number("$dir\plain")
    if ([Marks]::Close("$dir\plain") -lt $n) { throw 'lower' }
}
Check 'search tools see the same journal of C: as before' {
    cmd /c 'fsutil usn queryjournal C: >NUL 2>&1'
    Same ($LASTEXITCODE -eq 0) (-not $btrfs)
}

if ($btrfs) {
    Check 'our SET_XATTR request may not write trusted.EA' { Same ([Marks]::SetXattr($file, 'trusted.EA', [byte[]](1, 2, 3))) '0xC0000022' }
    Check 'our SET_XATTR request drops a kernel mark, and the file keeps its own' {
        $f = Signed 'xattr'
        $level = [Marks]::Level($f)
        Same ([Marks]::SetXattr($f, 'user.EA', [Marks]::UserList('WOB.X', '$KERNEL.PURGE.WOB'))) '0x00000000'
        Same (([Marks]::List($f) | Sort-Object) -join ' ') "$esb WOB.X"
        Same ([Marks]::Level($f)) $level
    }
    Check 'a snapshot has its own journal and no purge mark' {
        [Marks]::Subvolume($dir, 'sub')
        Copy-Item $signed "$dir\sub\f"
        Same ([Marks]::Sign("$dir\sub\f")) 'signed'
        Write-VolumeCache C
        [Marks]::Snapshot("$dir\sub", $dir, 'snap')
        if (([Marks]::Journal("$dir\snap\f") -split ' ')[1] -eq ([Marks]::Journal("$dir\sub\f") -split ' ')[1]) { throw 'same journal' }
        Same (Has "$dir\snap\f" $esb) $false
        Same ([Marks]::Level("$dir\snap\f")) 'none'
        if ([Marks]::Level("$dir\sub\f") -notlike 'level *') { throw 'the original lost its mark' }
    }
}

# For the second run. Linux reads lx-keep, writes to lx-write, and copies the mark of lx-keep to the others.
$keep = Signed 'lx-keep'
$write = Signed 'lx-write'
Copy-Item $signed "$dir\lx-target"
Copy-Item $signed "$dir\lx-user"
Set-Content "$dir\before.txt" ([Marks]::Level($keep)), ([Marks]::Number($write))
Write-VolumeCache C
Say 'MARKS done'
