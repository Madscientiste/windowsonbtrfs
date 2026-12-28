# Windows' kernel keeps marks on files that programs must not be able to write.
param([string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -Path "$(Split-Path -Parent $MyInvocation.MyCommand.Path)\Marks.cs"
$log = "$Out\results.txt"
$script:failed = 0
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; "PASS  $name" | Out-File -Append -Encoding ascii $log }
    catch { $script:failed++; "FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" | Out-File -Append -Encoding ascii $log }
}
function Same($got, $want) { if ("$got" -ne "$want") { throw "got '$got', wanted '$want'" } }

$dir = New-Item -ItemType Directory -Force C:\wobt\marks
$file = "$dir\plain"
'x' | Set-Content $file

Check 'a program can set its own mark' {
    Same ([Marks]::Set($file, 'WOB.OWN', 1)) '0x00000000'
    Same ([Marks]::List($file)) 'WOB.OWN'
}
Check 'a kernel mark from a program is dropped' {
    foreach ($name in '$Kernel.Wob', '$kernel.low', '$KERNEL.PURGE.WOB') { Same ([Marks]::Set($file, $name, 1)) '0x00000000' }
    Same ([Marks]::List($file)) 'WOB.OWN'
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
Check 'marks above 64 KB together are refused' {
    [IO.File]::WriteAllText("$dir\large", '')
    Same ([Marks]::Set("$dir\large", 'WOB.A', 40000)) '0x00000000'
    Same ([Marks]::Set("$dir\large", 'WOB.B', 40000)) '0xC0000050'
    Same ([Marks]::List("$dir\large")) 'WOB.A'
}
Check 'Windows can ask if short names are made' {
    $ntfs = (Get-Volume C).FileSystemType -eq 'NTFS' -and -not (Get-Service btrfs -ErrorAction SilentlyContinue)
    Same ([Marks]::ShortNames('C:\')) $ntfs
}
if ($script:failed) { throw "$script:failed checks failed" }
