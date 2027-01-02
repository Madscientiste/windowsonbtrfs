# The resize test (see test.sh). Each start of Windows runs the next phase:
#   0. turns the page file and the other paging files off, as a shrink needs, then restarts;
#   1. deletes the crash dump log of the last start, then restarts once more;
#   2. shrinks C: while two programs write files, then restarts;
#   3. checks the files, grows C: into all the free space, fills 16 GB of it, turns the paging files
#      on again, then restarts;
#   4. checks the files and the sizes once more.
# Every result goes to out\results.txt as PASS or FAIL.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
if (Test-Path "$job\cut.txt") { & "$job\cut.ps1" -Out $Out; return }
. "$job\content.ps1"
Add-Type -Path "$job\Length.cs"
Add-Type -Path "$job\Fill.cs"
$resize = "$job\wob-resize.exe"
$dir = 'C:\wobt\resize'
$log = "$Out\results.txt"
$phase = if (Test-Path "$Out\phase.txt") { [int](Get-Content "$Out\phase.txt") } else { 0 }
$target = [int64](Get-Content "$job\size-gib.txt") * 1GB
$script:failed = 0

function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; "PASS  $phase $name" | Out-File -Append -Encoding ascii $log }
    catch { $script:failed++; "FAIL  $phase $name  $(("$_" -replace '\s+', ' ').Trim())" | Out-File -Append -Encoding ascii $log }
}
function Same($got, $want) { if ("$got" -ne "$want") { throw "got '$got', wanted '$want'" } }

# Runs wob-resize with --json. Returns its exit code, and keeps what it said.
function Resize {
    "> wob-resize $args" | Out-File -Append -Encoding ascii "$Out\resize.txt"
    & $resize @args --json 2>&1 | Out-File -Append -Encoding ascii "$Out\resize.txt"
    $LASTEXITCODE
}
function Show { & $resize show C: --json | ConvertFrom-Json }
# The partition of C:, as Windows lists it. It has no letter: the driver's volume has it.
function PartitionOfC {
    $s = Show
    Get-Partition -DiskNumber $s.disk -PartitionNumber $s.partition.number
}
# The other partitions of the disk, one line each: number, start and size.
function Others {
    $c = PartitionOfC
    (Get-Partition -DiskNumber $c.DiskNumber | Where-Object PartitionNumber -ne $c.PartitionNumber |
        ForEach-Object { "$($_.PartitionNumber) $($_.Offset) $($_.Size)" }) -join '; '
}
function Sizes($s) { "file system $($s.file_system), partition $($s.partition.size), free after $($s.free_after)" }

function CheckFiles {
    Check 'every file that was called safe is whole' {
        $bad = @()
        $acked = Get-ChildItem $Out -Filter 'acked-*.txt' | ForEach-Object { Get-Content $_.FullName }
        foreach ($n in $acked) {
            $want = Content ([int]$n)
            $got = [IO.File]::ReadAllBytes("$dir\w$n.bin")
            if ([Convert]::ToBase64String($got) -ne [Convert]::ToBase64String($want)) { $bad += $n }
        }
        if ($acked.Count -lt 20) { throw "only $($acked.Count) files were written" }
        if ($bad) { throw "$($bad.Count) of $($acked.Count) files differ: $($bad[0..9] -join ', ')" }
        $bad = BadLarge $dir
        if ($bad) { throw "large files differ: $($bad -join ', ')" }
    }
}

# Restarts Windows after this phase. The runner then starts this script again.
# Reserves 16 files of 1 GB, writes a block every 64 MB through the cache, and reads each back from
# the disk. Their new chunks land in the space a grow added. Returns what failed.
function FillNewSpace {
    $fill = 'C:\wobt\fill'
    New-Item -ItemType Directory -Force $fill | Out-Null
    $block = New-Object byte[] (64KB)
    [Random]::new(7).NextBytes($block)
    $want = [Convert]::ToBase64String($block)
    $got = New-Object byte[] (64KB)
    for ($i = 0; $i -lt 16; $i++) {
        try {
            $f = [IO.FileStream]::new("$fill\f$i.bin", [IO.FileMode]::Create, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 4096, [IO.FileOptions]::WriteThrough)
            [Fill]::Reserve($f, 1GB)
            $f.SetLength(1GB)
            for ($at = 0; $at -lt 1GB; $at += 64MB) { $f.Position = $at; $f.Write($block, 0, $block.Length); $f.Flush($true) }
            $f.Close()
            # 0x20000000 is FILE_FLAG_NO_BUFFERING: the read comes from the disk.
            $f = [IO.FileStream]::new("$fill\f$i.bin", [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read, 4096, [IO.FileOptions]0x20000000)
            for ($at = 0; $at -lt 1GB; $at += 64MB) {
                $f.Position = $at
                if ($f.Read($got, 0, $got.Length) -ne $got.Length -or [Convert]::ToBase64String($got) -ne $want) { "file $i differs at $($at / 1MB) MB" }
            }
            $f.Close()
        } catch {
            "file ${i}: $(("$_" -replace '\s+', ' ').Trim())"
            if ($f) { $f.Dispose() }
        }
    }
}

function Next($phase) {
    $phase | Out-File -Encoding ascii "$Out\phase.txt"
    New-Item -ItemType File "$job\reboot" | Out-Null
}

if ($phase -eq 0) {
    & "$job\paging-files.ps1" -On $false
    $next = 1
} elseif ($phase -eq 1) {
    # Windows opens a log that an older start left behind as memory, and the driver then keeps its
    # place until the next restart.
    Remove-Item -Force -ErrorAction SilentlyContinue C:\DumpStack.log.tmp
    $next = 2
} elseif ($phase -eq 2) {
    Check 'Windows runs without paging files' {
        Same (Get-ChildItem C:\ -Force -Filter *.sys).Name ''
        Same (Test-Path C:\DumpStack.log.tmp) False
    }
    $before = Show
    $before | ConvertTo-Json -Depth 4 | Out-File -Encoding ascii "$Out\before.json"
    Others | Out-File -Encoding ascii "$Out\others.txt"
    "before: $(Sizes $before), data $($before.used), smallest $($before.smallest)" | Out-File -Append -Encoding ascii $log

    Check 'a size too small for the data is refused, and nothing changes' {
        Same (Resize shrink C: --size ($before.smallest - 1MB)) 1
        Same (Sizes (Show)) (Sizes $before)
    }
    Check 'a grow past the free space is refused, and nothing changes' {
        Same (Resize grow C: --size ($before.partition.size + $before.free_after + 1GB)) 1
        Same (Sizes (Show)) (Sizes $before)
    }
    Check 'a second change at the same time is refused' {
        $busy = [IO.File]::Open('C:\Windows\wob-resize.lock', 'OpenOrCreate', 'Write', 'None')
        try { Same (Resize grow C:) 1 } finally { $busy.Close() }
        if (!(Select-String -Quiet "$Out\resize.txt" -Pattern 'another wob-resize is still busy')) { throw 'it did not say why' }
        Same (Sizes (Show)) (Sizes $before)
    }

    New-Item -ItemType Directory -Force $dir | Out-Null
    WriteLarge $dir
    $writers = foreach ($w in 1, 2) {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList @(
            '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$job\writer.ps1",
            $dir, $w, "$Out\acked-$w.txt", "$dir\stop")
    }
    for ($t = 0; $t -lt 120 -and (Get-ChildItem $Out -Filter 'acked-*.txt').Count -lt 2; $t++) { Start-Sleep 1 }
    $took = Measure-Command { $code = Resize shrink C: --size $target }
    "the shrink took $([int]$took.TotalSeconds) s" | Out-File -Append -Encoding ascii $log
    New-Item -ItemType File "$dir\stop" | Out-Null
    $writers | Wait-Process
    $after = Show
    "after the shrink: $(Sizes $after)" | Out-File -Append -Encoding ascii $log

    Check 'the shrink succeeds while files are written' { Same $code 0 }
    Check 'the driver moved data during the shrink' {
        if (-not (Select-String -Quiet -Path "$Out\resize.txt" -Pattern 'The driver moves the data')) { throw 'no data was moved' }
    }
    Check 'the old partition table is saved' {
        Same (Get-Item C:\ProgramData\WindowsOnBtrfs\partition-table-disk*-1.gpt).Length 17920
    }
    Check 'C: and its partition have the new size' {
        Same (Sizes $after) "file system $target, partition $target, free after $($before.free_after + $before.partition.size - $target)"
    }
    Check 'Windows sees the smaller partition' { Same (PartitionOfC).Size $target }
    Check 'the volume gives programs its new length' { Same ([Length]::Of('C:')) $target }
    Check 'the other partitions stay' { Same (Others) (Get-Content "$Out\others.txt") }
    CheckFiles
    $after | ConvertTo-Json -Depth 4 | Out-File -Encoding ascii "$Out\shrunk.json"
    $next = 3
} elseif ($phase -eq 3) {
    $before = Get-Content "$Out\before.json" | ConvertFrom-Json
    $shrunk = Get-Content "$Out\shrunk.json" | ConvertFrom-Json
    CheckFiles
    Check 'the sizes are the same after a restart' { Same (Sizes (Show)) (Sizes $shrunk) }
    # All the free space, down to a whole MiB.
    $all = [math]::Floor(($before.partition.size + $before.free_after) / 1MB) * 1MB
    "C: grows to $all" | Out-File -Append -Encoding ascii $log
    Check 'the grow succeeds' { Same (Resize grow C:) 0 }
    Check 'C: and its partition take all the free space' {
        Same (Sizes (Show)) "file system $all, partition $all, free after $($before.partition.size + $before.free_after - $all)"
    }
    Check 'Windows sees the larger partition' { Same (PartitionOfC).Size $all }
    Check 'the volume gives programs its new length' { Same ([Length]::Of('C:')) $all }
    Check 'Windows sees the larger volume' {
        $size = (Get-Volume C).Size
        if ($size -le $shrunk.file_system) { throw "Windows still says $size bytes" }
    }
    Check 'the other partitions stay' { Same (Others) (Get-Content "$Out\others.txt") }
    Check 'files can fill the new space before a restart' {
        $failed = @(FillNewSpace)
        if ($failed) { throw "$($failed.Count) failures: $($failed[0..4] -join ' | ')" }
    }
    "$all" | Out-File -Encoding ascii "$Out\grown.txt"
    & "$job\paging-files.ps1" -On $true
    $next = 4
} else {
    $before = Get-Content "$Out\before.json" | ConvertFrom-Json
    CheckFiles
    $all = [int64](Get-Content "$Out\grown.txt")
    Check 'the sizes are the same after a restart' {
        Same (Sizes (Show)) "file system $all, partition $all, free after $($before.partition.size + $before.free_after - $all)"
    }
    Check 'Windows has its page file again' { if (-not (Get-CimInstance Win32_PageFileUsage)) { throw 'no page file' } }
    Check 'the volume gives programs its length' { Same ([Length]::Of('C:')) $all }
    Check 'the other partitions stay' { Same (Others) (Get-Content "$Out\others.txt") }
    'DONE' | Out-File -Append -Encoding ascii $log
}
if ($script:failed) { throw "$($script:failed) checks failed" }
if ($next) { Next $next }
