# Writes files while another thread changes the same memory. Every block must still be readable afterwards.
Add-Type -Path "$PSScriptRoot\ChangingMemory.cs"
function Change { [ChangingMemory]::Run($Dir) }
