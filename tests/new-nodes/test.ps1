# Three threads create pipes for Linux, while a fourth one takes snapshots. Each snapshot saves the disk.
# The disk check then finds a file without its name in any of them.
Add-Type -Path "$PSScriptRoot\NewNodes.cs"
function Change { [NewNodes]::Run("$Dir\nodes", $Seconds) }
