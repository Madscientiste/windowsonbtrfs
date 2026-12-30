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
        Check 'a write that Windows finds in the log of Linux drops the mark' {
            Same ([Marks]::Level("$dir\lx-log")) 'none'
            Same (Has "$dir\lx-log" $esb) $false
        }
        # Linux writes such a file in place, so after a crash its data may not match its stamp.
        Check 'a NODATACOW file keeps no purge mark over a restart' {
            Same ([Marks]::Level("$dir\nocow")) 'none'
            Same (Has "$dir\nocow" $esb) $false
        }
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
# The SMB server runs in kernel mode, and sets marks for a remote user. WOB.SMB shows that the request got through.
Check 'a kernel mark sent over SMB is dropped' {
    New-SmbShare -Name wobt -Path C:\wobt -FullAccess Everyone | Out-Null
    'x' | Set-Content "$dir\smb"
    foreach ($name in '$KERNEL.PURGE.WOB', 'WOB.SMB') { Same ([Marks]::Set('\\127.0.0.1\wobt\marks\smb', $name, 1)) '0x00000000' }
    Same ([Marks]::List("$dir\smb") -join ' ') 'WOB.SMB'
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
# The app service asks so for the files of each package that comes with Windows, at its first start.
Check 'marks asked by name on a file without marks come back empty' {
    'x' | Set-Content "$dir\no-marks"
    Same ([Marks]::Query("$dir\no-marks", '$KERNEL.PURGE.APPXFICACHE', 'WOB.X')) '0x00000000 $KERNEL.PURGE.APPXFICACHE=0 WOB.X=0'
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
# The lazy writer saves cached data a few seconds later, but the mark has to go at the write itself.
Check 'a mark goes at the write, while the file stays open' {
    $f = Signed 'held'
    $s = [Marks]::Writer($f)
    try {
        $s.WriteByte(1)
        $s.Flush()
        Same (Has $f $esb) $false
    } finally { $s.Dispose() }
    Same ([Marks]::Level($f)) 'none'
}
Check 'a write raises the number at once, while the file stays open' {
    $f = "$dir\held-number"
    'x' | Set-Content $f
    $n = @([Marks]::Number($f))
    $s = [Marks]::Writer($f)
    try {
        foreach ($i in 1..2) { $s.WriteByte(1); $s.Flush(); $n += [Marks]::Number($f) }
        Start-Sleep 5
        $n += [Marks]::Number($f)
    } finally { $s.Dispose() }
    $n += [Marks]::Number($f)
    Say "MARKS INFO numbers: before, first write, second write, 5 s later, closed: $n"
    if ($n[1] -le $n[0]) { throw "still $($n[0])" }
}
Check 'a write after a close record raises the number, while the file stays open' {
    $f = "$dir\held-close"
    'x' | Set-Content $f
    $s = [Marks]::Writer($f)
    try {
        $s.WriteByte(1); $s.Flush()
        $closed = [Marks]::Close($f)
        $s.WriteByte(1); $s.Flush()
        $n = [Marks]::Number($f)
    } finally { $s.Dispose() }
    if ($n -le $closed) { throw "still $closed" }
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
    Check 'a block clone into a file drops the mark' {
        $f = Signed 'cloned'
        [IO.File]::WriteAllBytes("$dir\zeros", (New-Object byte[] 4096))
        [Marks]::Clone("$dir\zeros", $f)
        Same (Has $f $esb) $false
        Same ([Marks]::Level($f)) 'none'
    }
    Check 'a NODATACOW file can take a mark' {
        $f = "$dir\nocow"
        [IO.File]::WriteAllBytes($f, [byte[]]@())
        [Marks]::NoCow($f)
        [IO.File]::WriteAllBytes($f, [IO.File]::ReadAllBytes($signed))
        Same ([Marks]::Sign($f)) 'signed'
        if (-not (Has $f $esb)) { throw "no $esb after signing" }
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
# Last, it writes to lx-log with fsync and crashes, so Windows finds that write in the log of Linux.
$keep = Signed 'lx-keep'
$write = Signed 'lx-write'
$log = Signed 'lx-log'
Copy-Item $signed "$dir\lx-target"
Copy-Item $signed "$dir\lx-user"
Set-Content "$dir\before.txt" ([Marks]::Level($keep)), ([Marks]::Number($write))
Write-VolumeCache C
Say 'MARKS done'
