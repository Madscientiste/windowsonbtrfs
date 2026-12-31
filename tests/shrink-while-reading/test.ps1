# Shortens files while Windows still reads ahead in them. WinBtrfs 1.10 can freeze Windows there.
Add-Type -Path "$PSScriptRoot\Shrink.cs"
function Change { Pass "$([Shrink]::Run($Dir, 16, $Seconds)) rounds, no program got stuck and every byte is right" }
