# Four programs create the same file at once, many times. WinBtrfs 1.10 can create it twice.
Add-Type -Path "$PSScriptRoot\SameName.cs"
function Change { Pass "$([SameName]::Run($Dir, $Seconds)) created once" }
