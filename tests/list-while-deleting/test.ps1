# Lists a folder in four threads, while other threads make, rename and delete junctions, symbolic links, folders and pipes in it.
Add-Type -Path "$PSScriptRoot\ListWhileDeleting.cs"
function Change { Pass "$([ListWhileDeleting]::Run($Dir, $Seconds)), and each list had the right links" }
