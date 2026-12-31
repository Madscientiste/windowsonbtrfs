# Two threads make the same file longer at the same moment, while a third one saves it. The file must keep the longer
# size, and each block must reach the disk.
# The bad moments are very short: use a driver from DEFINE=SLOW_SIZE=20 system/driver/build.sh, which waits there.
Add-Type -Path "$PSScriptRoot\GrowingFile.cs"
function Change { [GrowingFile]::Run("$Dir\growing.bin", $Seconds) }
