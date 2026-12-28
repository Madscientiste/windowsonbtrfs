# The Windows that was there first, after another Windows was installed beside it.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$format = [System.IO.DriveInfo]::new('C').DriveFormat
if ($format -ne 'NTFS') { throw "C: is $format, so this is not the old Windows" }
chkdsk C: | Out-File -Encoding ascii "$Out\chkdsk.txt"
if ($LASTEXITCODE -ne 0) { throw "chkdsk found errors on C: ($LASTEXITCODE)" }
'the old Windows starts, and its disk has no errors' | Out-File -Encoding ascii "$Out\results.txt"
